import { useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { getTicketAnalytics } from '../../api/devTickets'
import { STATUS_DOT as STATUS_BAR, STATUS_LABEL } from './ticketUtils'
import { cn } from '../../utils/cn'

const RANGES = [
  { days: 7, label: '7 hari' },
  { days: 30, label: '30 hari' },
  { days: 90, label: '90 hari' },
  { days: 0, label: 'Semua' },
]

const fmtDay = (d) => new Date(`${d}T00:00:00`).toLocaleDateString('id-ID', { day: 'numeric', month: 'short' })

function formatHours(h) {
  if (!h) return '–'
  if (h < 48) return `${h.toFixed(1)} jam`
  return `${(h / 24).toFixed(1)} hari`
}

function Card({ title, children, className }) {
  return (
    <section className={cn('rounded-lg border border-surface-border bg-surface-card p-4', className)}>
      <h3 className="mb-3 text-sm font-semibold text-text-primary">{title}</h3>
      {children}
    </section>
  )
}

function Kpi({ label, value, hint }) {
  return (
    <div className="rounded-lg border border-surface-border bg-surface-card p-4">
      <div className="text-xs text-text-secondary">{label}</div>
      <div className="mt-1 text-2xl font-bold text-text-primary">{value}</div>
      {hint && <div className="mt-0.5 text-xs text-text-tertiary">{hint}</div>}
    </div>
  )
}

// Ranked rows: label, proportional bar, count and share of the total.
// Zero rows stay listed (dimmed) so the set of categories never shifts.
function Rows({ items, labelOf = (k) => k, colorOf }) {
  const max = Math.max(1, ...items.map((i) => i.count))
  const sum = items.reduce((n, i) => n + i.count, 0)
  if (!items.length) return <p className="py-10 text-center text-xs text-text-tertiary">Belum ada data</p>
  return (
    <ul className="space-y-3">
      {items.map((i) => (
        <li key={i.key} className={cn('grid grid-cols-[minmax(80px,120px)_1fr_auto] items-center gap-3', !i.count && 'opacity-50')}>
          <span className="truncate text-[13px] text-text-secondary" title={labelOf(i.key)}>
            {labelOf(i.key)}
          </span>
          <span className="h-2 overflow-hidden rounded-full bg-surface-hover">
            <span
              className={cn('block h-full rounded-full', colorOf?.(i.key) || 'bg-info')}
              style={{ width: `${(i.count / max) * 100}%` }}
            />
          </span>
          <span className="flex min-w-[64px] items-baseline justify-end gap-1.5 tabular-nums">
            <b className="text-[13px] text-text-primary">{i.count}</b>
            <span className="w-9 text-right text-[11px] text-text-tertiary">{sum ? Math.round((i.count / sum) * 100) : 0}%</span>
          </span>
        </li>
      ))}
    </ul>
  )
}

const TREND_H = 150

// Daily columns, two per day: reported (primary) beside finished (success).
function Trend({ points }) {
  const [hover, setHover] = useState(null)
  const max = Math.max(1, ...points.flatMap((p) => [p.reported, p.done]))
  const top = max <= 4 ? 4 : Math.ceil(max / 4) * 4
  const ticks = [top, top / 2, 0]
  const labelEvery = Math.max(1, Math.ceil(points.length / 8))
  const hp = hover != null ? points[hover] : null

  return (
    <div className="flex gap-2">
      <div className="relative w-6 shrink-0" style={{ height: TREND_H }}>
        {ticks.map((t) => (
          <span key={t} className="absolute right-0 -translate-y-1/2 text-[11px] tabular-nums text-text-tertiary" style={{ top: `${100 - (t / top) * 100}%` }}>
            {t}
          </span>
        ))}
      </div>
      <div className="relative min-w-0 flex-1">
        <div className="relative" style={{ height: TREND_H }} onMouseLeave={() => setHover(null)}>
          {ticks.map((t) => (
            <div key={t} className="absolute inset-x-0 border-t border-dashed border-surface-border" style={{ top: `${100 - (t / top) * 100}%` }} />
          ))}
          <div className="absolute inset-0 flex items-end gap-[3px]">
            {points.map((p, i) => (
              <div
                key={p.date}
                onMouseEnter={() => setHover(i)}
                className={cn('flex h-full flex-1 items-end justify-center gap-px rounded-sm', hover === i && 'bg-surface-hover')}
              >
                <div className="w-full max-w-[10px] rounded-t-[3px] bg-primary" style={{ height: `${(p.reported / top) * 100}%`, minHeight: p.reported ? 3 : 0 }} />
                <div className="w-full max-w-[10px] rounded-t-[3px] bg-success" style={{ height: `${(p.done / top) * 100}%`, minHeight: p.done ? 3 : 0 }} />
              </div>
            ))}
          </div>
          {hp && (
            <div
              className="pointer-events-none absolute top-0 z-10 whitespace-nowrap rounded-md border border-surface-border bg-surface-card px-2.5 py-1.5 text-xs shadow-lg"
              style={{ left: `${((hover + 0.5) / points.length) * 100}%`, transform: `translateX(${hover > points.length / 2 ? '-105%' : '5%'})` }}
            >
              <div className="mb-1 font-medium text-text-primary">{fmtDay(hp.date)}</div>
              <div className="flex items-center gap-1.5 text-text-secondary">
                <span className="h-2 w-2 rounded-sm bg-primary" /> Dilaporkan <b className="ml-1 text-text-primary">{hp.reported}</b>
              </div>
              <div className="flex items-center gap-1.5 text-text-secondary">
                <span className="h-2 w-2 rounded-sm bg-success" /> Selesai dev <b className="ml-1 text-text-primary">{hp.done}</b>
              </div>
            </div>
          )}
        </div>
        <div className="mt-1.5 flex gap-[3px]">
          {points.map((p, i) => (
            <span key={p.date} className="relative h-4 flex-1">
              {i % labelEvery === 0 && (
                <span className="absolute left-1/2 -translate-x-1/2 whitespace-nowrap text-[11px] text-text-tertiary">{fmtDay(p.date)}</span>
              )}
            </span>
          ))}
        </div>
      </div>
    </div>
  )
}

const PRIORITY_COLOR = { Low: 'bg-text-tertiary', Medium: 'bg-warning', High: 'bg-danger/70', Critical: 'bg-danger' }
const CATEGORY_COLOR = { Bug: 'bg-danger', Request: 'bg-info', Improvement: 'bg-success' }

export default function TicketAnalytics() {
  const [days, setDays] = useState(30)
  const { data, isLoading } = useQuery({
    queryKey: ['dev-tickets-analytics', days],
    queryFn: () => getTicketAnalytics(days),
    placeholderData: keepPreviousData,
  })
  const a = data?.data

  return (
    <div className="space-y-4">
      <div className="flex items-center justify-between gap-2">
        <p className="text-xs text-text-secondary">Berdasarkan tanggal tiket dilaporkan</p>
        <div className="flex gap-1 rounded-lg border border-surface-border bg-surface-card p-1">
          {RANGES.map((r) => (
            <button
              key={r.days}
              onClick={() => setDays(r.days)}
              className={cn(
                'rounded-md px-3 py-1 text-[13px] font-medium transition-colors',
                days === r.days ? 'bg-primary text-on-primary' : 'text-text-secondary hover:bg-surface-hover',
              )}
            >
              {r.label}
            </button>
          ))}
        </div>
      </div>

      {isLoading || !a ? (
        <div className="py-16 text-center text-sm text-text-tertiary">Memuat analitik…</div>
      ) : (
        <>
          <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
            <Kpi label="Total tiket" value={a.total} />
            <Kpi label="Belum selesai" value={a.unfinished} hint="Open, Re Open, In Progress, Need Info" />
            <Kpi label="Rasio Re Open" value={`${a.reopen_rate.toFixed(1)}%`} hint="Tiket yang saat ini dibuka ulang" />
            <Kpi label="Rata-rata penyelesaian" value={formatHours(a.avg_resolve_hrs)} hint="Dilaporkan → selesai dev" />
          </div>

          <Card title={`Tren harian · ${a.trend.length} hari terakhir`}>
            <div className="mb-3 flex gap-4 text-xs text-text-secondary">
              <span className="inline-flex items-center gap-1.5"><span className="h-2.5 w-2.5 rounded-sm bg-primary" /> Dilaporkan</span>
              <span className="inline-flex items-center gap-1.5"><span className="h-2.5 w-2.5 rounded-sm bg-success" /> Selesai dev</span>
            </div>
            <Trend points={a.trend} />
          </Card>

          <div className="grid gap-3 lg:grid-cols-3">
            <Card title="Per status" className="lg:col-span-2">
              <Rows items={a.status} labelOf={(k) => STATUS_LABEL[k] || k} colorOf={(k) => STATUS_BAR[k]} />
            </Card>
            <Card title="Per priority">
              <Rows items={a.priority} colorOf={(k) => PRIORITY_COLOR[k]} />
            </Card>
            <Card title="Per kategori">
              <Rows items={a.category} colorOf={(k) => CATEGORY_COLOR[k]} />
            </Card>
            <Card title="Per platform" className="lg:col-span-2">
              <Rows items={a.platform} colorOf={() => 'bg-info'} />
            </Card>
            <Card title="Modul dengan tiket belum selesai terbanyak" className="lg:col-span-3">
              <Rows items={a.modules} colorOf={() => 'bg-warning'} />
            </Card>
          </div>
        </>
      )}
    </div>
  )
}
