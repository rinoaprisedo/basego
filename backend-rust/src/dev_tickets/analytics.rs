use std::collections::HashMap;

use chrono::{DateTime, Duration, FixedOffset, NaiveDate, Utc};
use serde::Serialize;
use sqlx::PgPool;

use super::model::*;
use super::service::wib;

#[derive(Serialize, Debug, PartialEq)]
pub struct Bucket {
    pub key: String,
    pub count: i64,
}

#[derive(Serialize, Debug)]
pub struct DayPoint {
    pub date: String,
    pub reported: i64,
    pub done: i64,
}

#[derive(Serialize, Debug)]
pub struct Analytics {
    pub days: i64,
    pub total: i64,
    pub unfinished: i64,
    pub reopen_rate: f64,
    pub avg_resolve_hrs: f64,
    pub status: Vec<Bucket>,
    pub priority: Vec<Bucket>,
    pub category: Vec<Bucket>,
    pub platform: Vec<Bucket>,
    pub modules: Vec<Bucket>,
    pub trend: Vec<DayPoint>,
}

fn is_finished(status: &str) -> bool {
    status == STATUS_DONE_DEV || status == STATUS_DEPLOYED || status == STATUS_CLOSED
}

fn day_key(t: &DateTime<Utc>, tz: &FixedOffset) -> String {
    t.with_timezone(tz).format("%Y-%m-%d").to_string()
}

/// Aggregates tickets reported in the last `days` days (0 = all time).
pub async fn analytics(db: &PgPool, days: i64) -> Result<Analytics, sqlx::Error> {
    type Row = (String, String, String, String, String, DateTime<Utc>, Option<DateTime<Utc>>);
    let base = "SELECT platform, priority, category, status, module, reported_on, dev_at FROM dev_tickets WHERE deleted_at IS NULL";
    let rows: Vec<Row> = if days > 0 {
        sqlx::query_as(&format!("{base} AND reported_on >= $1")).bind(Utc::now() - Duration::days(days)).fetch_all(db).await?
    } else {
        sqlx::query_as(base).fetch_all(db).await?
    };
    Ok(compute(rows, days, Utc::now()))
}

fn compute(rows: Vec<(String, String, String, String, String, DateTime<Utc>, Option<DateTime<Utc>>)>, days: i64, now: DateTime<Utc>) -> Analytics {
    let tz = wib();
    let mut a = Analytics {
        days,
        total: 0,
        unfinished: 0,
        reopen_rate: 0.0,
        avg_resolve_hrs: 0.0,
        status: vec![],
        priority: vec![],
        category: vec![],
        platform: vec![],
        modules: vec![],
        trend: vec![],
    };
    let (mut status, mut priority, mut category, mut platform, mut module) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
    let trend_days = if days <= 0 { 90 } else { days };
    let today: NaiveDate = now.with_timezone(&tz).date_naive();
    let mut points: Vec<DayPoint> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for i in 0..trend_days {
        let d = (today + Duration::days(i - trend_days + 1)).format("%Y-%m-%d").to_string();
        index.insert(d.clone(), i as usize);
        points.push(DayPoint { date: d, reported: 0, done: 0 });
    }

    let (mut resolve_sum, mut resolved, mut reopened) = (0f64, 0i64, 0i64);
    for (plat, prio, cat, st, module_name, reported_on, dev_at) in rows {
        a.total += 1;
        *status.entry(st.clone()).or_insert(0i64) += 1;
        *priority.entry(prio).or_insert(0i64) += 1;
        *category.entry(cat).or_insert(0i64) += 1;
        for p in plat.split(',') {
            let p = p.trim();
            if !p.is_empty() {
                *platform.entry(p.to_string()).or_insert(0i64) += 1;
            }
        }
        if st == STATUS_REOPEN {
            reopened += 1;
        }
        if !is_finished(&st) {
            a.unfinished += 1;
            *module.entry(module_name).or_insert(0i64) += 1;
        }
        if let Some(&i) = index.get(&day_key(&reported_on, &tz)) {
            points[i].reported += 1;
        }
        if is_finished(&st) {
            if let Some(dev_at) = dev_at {
                if let Some(&i) = index.get(&day_key(&dev_at, &tz)) {
                    points[i].done += 1;
                }
                let h = (dev_at - reported_on).num_milliseconds() as f64 / 3_600_000.0;
                if h >= 0.0 {
                    resolve_sum += h;
                    resolved += 1;
                }
            }
        }
    }
    if a.total > 0 {
        a.reopen_rate = reopened as f64 * 100.0 / a.total as f64;
    }
    if resolved > 0 {
        a.avg_resolve_hrs = resolve_sum / resolved as f64;
    }
    a.status = ordered(&status, STATUSES);
    a.priority = ordered(&priority, PRIORITIES);
    a.category = ordered(&category, CATEGORIES);
    a.platform = ordered(&platform, PLATFORMS);
    a.modules = top(module, 8);
    a.trend = points;
    a
}

/// Every key of `order` (zeros included, so bars keep their slot).
fn ordered(m: &HashMap<String, i64>, order: &[&str]) -> Vec<Bucket> {
    order.iter().map(|k| Bucket { key: k.to_string(), count: m.get(*k).copied().unwrap_or(0) }).collect()
}

fn top(m: HashMap<String, i64>, n: usize) -> Vec<Bucket> {
    let mut out: Vec<Bucket> = m.into_iter().map(|(key, count)| Bucket { key, count }).collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.key.cmp(&b.key)));
    out.truncate(n);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_sorts_by_count_then_key_and_truncates() {
        let m: HashMap<String, i64> = [("b", 2), ("a", 2), ("c", 5), ("d", 1)].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        let t = top(m, 3);
        let keys: Vec<&str> = t.iter().map(|b| b.key.as_str()).collect();
        assert_eq!(keys, ["c", "a", "b"]);
    }

    #[test]
    fn compute_counts_and_trend() {
        let now = Utc::now();
        let rows = vec![
            ("Android, iOS".into(), "High".into(), "Bug".into(), "open".into(), "Login".into(), now, None),
            ("Backend".into(), "Low".into(), "Bug".into(), "done_dev".into(), "Pay".into(), now - Duration::hours(2), Some(now)),
        ];
        let a = compute(rows, 7, now);
        assert_eq!(a.total, 2);
        assert_eq!(a.unfinished, 1);
        assert_eq!(a.trend.len(), 7);
        assert!((a.avg_resolve_hrs - 2.0).abs() < 0.01);
        assert_eq!(a.platform[0].count, 1); // Android
        assert_eq!(a.status.len(), STATUSES.len());
    }
}
