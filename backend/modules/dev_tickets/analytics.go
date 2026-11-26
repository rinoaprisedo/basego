package dev_tickets

import (
	"sort"
	"strings"
	"time"
)

type Bucket struct {
	Key   string `json:"key"`
	Count int64  `json:"count"`
}

type DayPoint struct {
	Date     string `json:"date"` // YYYY-MM-DD, WIB
	Reported int64  `json:"reported"`
	Done     int64  `json:"done"` // tickets whose dev work finished that day
}

type Analytics struct {
	Days          int        `json:"days"`
	Total         int64      `json:"total"`
	Unfinished    int64      `json:"unfinished"`      // open, reopen, in_progress, need_info
	ReopenRate    float64    `json:"reopen_rate"`     // percent of tickets in the range currently reopened
	AvgResolveHrs float64    `json:"avg_resolve_hrs"` // reported → dev_at, finished tickets only
	Status        []Bucket   `json:"status"`
	Priority      []Bucket   `json:"priority"`
	Category      []Bucket   `json:"category"`
	Platform      []Bucket   `json:"platform"`
	Modules       []Bucket   `json:"modules"` // top 8 by unfinished tickets
	Trend         []DayPoint `json:"trend"`
}

func isFinished(status string) bool {
	return status == StatusDoneDev || status == StatusDeployed || status == StatusClosed
}

// Analytics aggregates tickets reported in the last `days` days (0 = all
// time). The trend always spans the window (all time → last 90 days).
func (s *Service) Analytics(days int) (Analytics, error) {
	a := Analytics{Days: days}
	var rows []Ticket
	q := s.db.Select("id, platform, priority, category, status, module, reported_on, dev_at")
	if days > 0 {
		q = q.Where("reported_on >= ?", time.Now().AddDate(0, 0, -days))
	}
	if err := q.Find(&rows).Error; err != nil {
		return a, err
	}

	status, priority, category, platform, module := map[string]int64{}, map[string]int64{}, map[string]int64{}, map[string]int64{}, map[string]int64{}
	trendDays := days
	if trendDays <= 0 {
		trendDays = 90
	}
	today := time.Now().In(wib)
	points := make([]DayPoint, trendDays)
	index := map[string]int{}
	for i := range points {
		d := today.AddDate(0, 0, i-trendDays+1).Format("2006-01-02")
		points[i].Date, index[d] = d, i
	}

	var resolveSum float64
	var resolved, reopened int64
	for _, t := range rows {
		a.Total++
		status[t.Status]++
		priority[t.Priority]++
		category[t.Category]++
		for _, p := range strings.Split(t.Platform, ",") {
			if p = strings.TrimSpace(p); p != "" {
				platform[p]++
			}
		}
		if t.Status == StatusReopen {
			reopened++
		}
		if !isFinished(t.Status) {
			a.Unfinished++
			module[t.Module]++
		}
		if i, ok := index[t.ReportedOn.In(wib).Format("2006-01-02")]; ok {
			points[i].Reported++
		}
		if isFinished(t.Status) && t.DevAt != nil {
			if i, ok := index[t.DevAt.In(wib).Format("2006-01-02")]; ok {
				points[i].Done++
			}
			if h := t.DevAt.Sub(t.ReportedOn).Hours(); h >= 0 {
				resolveSum += h
				resolved++
			}
		}
	}
	if a.Total > 0 {
		a.ReopenRate = float64(reopened) * 100 / float64(a.Total)
	}
	if resolved > 0 {
		a.AvgResolveHrs = resolveSum / float64(resolved)
	}

	a.Status = ordered(status, Statuses)
	a.Priority = ordered(priority, Priorities)
	a.Category = ordered(category, Categories)
	a.Platform = ordered(platform, Platforms)
	a.Modules = top(module, 8)
	a.Trend = points
	return a, nil
}

// ordered lists every key of `order` (zeros included, so bars keep their slot).
func ordered(m map[string]int64, order []string) []Bucket {
	out := make([]Bucket, 0, len(order))
	for _, k := range order {
		out = append(out, Bucket{k, m[k]})
	}
	return out
}

func top(m map[string]int64, n int) []Bucket {
	out := make([]Bucket, 0, len(m))
	for k, v := range m {
		out = append(out, Bucket{k, v})
	}
	sort.Slice(out, func(i, j int) bool {
		if out[i].Count != out[j].Count {
			return out[i].Count > out[j].Count
		}
		return out[i].Key < out[j].Key
	})
	if len(out) > n {
		out = out[:n]
	}
	return out
}
