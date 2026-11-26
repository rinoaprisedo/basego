import { useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { getTicketAnalytics } from '../../api/devTickets'
import { Bug, MessageSquarePlus, Monitor, TrendingUp } from 'lucide-react'
import { STATUS_DOT as STATUS_BAR, STATUS_LABEL } from './ticketUtils'
import { PLATFORM_ICON } from './TicketBits'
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

const pct = (n, sum) => (sum ? Math.round((n / sum) * 100) : 0)

function Legend({ items, labelOf = (k) => k, dotOf, className }) {
  const sum = items.reduce((n, i) => n + i.count, 0)
  return (
    <ul className={cn('grid gap-x-8 gap-y-1.5', className)}>
      {items.map((i) => (
        <li key={i.key} className={cn('flex items-center gap-2 text-[13px]', !i.count && 'opacity-45')}>
          <span className={cn('h-2.5 w-2.5 shrink-0 rounded-full', dotOf(i.key))} />
          <span className="truncate text-text-secondary">{labelOf(i.key)}</span>
          <b className="ml-auto tabular-nums text-text-primary">{i.count}</b>
          <span className="w-9 text-right text-[11px] tabular-nums text-text-tertiary">{pct(i.count, sum)}%</span>
        </li>
      ))}
    </ul>
  )
}

// One segmented bar for the whole pipeline, legend underneath.
function Pipeline({ items }) {
  const sum = items.reduce((n, i) => n + i.count, 0)
  return (
    <div>
      <div className="mb-4 flex h-5 gap-0.5 overflow-hidden rounded-full bg-surface-hover">
        {items
          .filter((i) => i.count)
          .map((i) => (
            <div
              key={i.key}
              title={`${STATUS_LABEL[i.key]}: ${i.count}`}
              className={cn('h-full first:rounded-l-full last:rounded-r-full', STATUS_BAR[i.key])}
              style={{ width: `${(i.count / sum) * 100}%` }}
            />
          ))}
      </div>
      <Legend items={items} labelOf={(k) => STATUS_LABEL[k] || k} dotOf={(k) => STATUS_BAR[k]} className="sm:grid-cols-2 lg:grid-cols-4" />
    </div>
  )
}

const PRIORITY_STROKE = { Low: 'stroke-slate-400', Medium: 'stroke-amber-500', High: 'stroke-orange-600', Critical: 'stroke-red-600' }
const PRIORITY_DOT = { Low: 'bg-slate-400', Medium: 'bg-amber-500', High: 'bg-orange-600', Critical: 'bg-red-600' }

function Donut({ items }) {
  const sum = items.reduce((n, i) => n + i.count, 0)
  const R = 42
  const C = 2 * Math.PI * R
  let offset = 0
  return (
    <div className="flex flex-col items-center gap-5 sm:flex-row lg:flex-col xl:flex-row">
      <div className="relative h-36 w-36 shrink-0">
        <svg viewBox="0 0 100 100" className="h-full w-full -rotate-90">
          <circle cx="50" cy="50" r={R} fill="none" strokeWidth="12" className="stroke-surface-hover" />
          {items
            .filter((i) => i.count)
            .map((i) => {
              const len = (i.count / sum) * C
              const el = (
                <circle
                  key={i.key}
                  cx="50"
                  cy="50"
                  r={R}
                  fill="none"
                  strokeWidth="12"
                  strokeDasharray={`${Math.max(0, len - 1.5)} ${C}`}
                  strokeDashoffset={-offset}
                  className={PRIORITY_STROKE[i.key]}
                >
                  <title>{`${i.key}: ${i.count}`}</title>
                </circle>
              )
              offset += len
              return el
            })}
        </svg>
        <div className="absolute inset-0 flex flex-col items-center justify-center">
          <span className="text-2xl font-bold leading-none text-text-primary">{sum}</span>
          <span className="mt-1 text-[11px] text-text-tertiary">tiket</span>
        </div>
      </div>
      <div className="w-full min-w-0 flex-1">
        <Legend items={items} dotOf={(k) => PRIORITY_DOT[k]} />
      </div>
    </div>
  )
}

const CATEGORY_TILE = {
  Bug: { icon: Bug, cls: 'bg-red-50 text-red-700 dark:bg-red-950/60 dark:text-red-300' },
  Request: { icon: MessageSquarePlus, cls: 'bg-sky-50 text-sky-700 dark:bg-sky-950/60 dark:text-sky-300' },
  Improvement: { icon: TrendingUp, cls: 'bg-green-50 text-green-700 dark:bg-green-950/60 dark:text-green-300' },
}

function CategoryTiles({ items }) {
  const sum = items.reduce((n, i) => n + i.count, 0)
  return (
    <div className="grid gap-2.5">
      {items.map((i) => {
        const t = CATEGORY_TILE[i.key] || CATEGORY_TILE.Bug
        const Icon = t.icon
        return (
          <div key={i.key} className={cn('flex items-center gap-3 rounded-xl px-4 py-3', t.cls)}>
            <Icon size={20} className="shrink-0" />
            <span className="text-[13px] font-medium">{i.key}</span>
            <span className="ml-auto text-2xl font-bold tabular-nums leading-none">{i.count}</span>
            <span className="w-9 text-right text-[11px] opacity-70">{pct(i.count, sum)}%</span>
          </div>
        )
      })}
    </div>
  )
}

// Heat tiles: the more tickets, the stronger the tint.
function PlatformTiles({ items }) {
  const max = Math.max(1, ...items.map((i) => i.count))
  return (
    <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-3 lg:grid-cols-5">
      {items.map((i) => {
        const Icon = PLATFORM_ICON[i.key] || Monitor
        return (
          <div
            key={i.key}
            className="rounded-xl border border-surface-border p-3"
            style={{ backgroundColor: `rgb(var(--c-info) / ${0.04 + (i.count / max) * 0.22})` }}
          >
            <Icon size={18} className="text-info" />
            <div className="mt-3 text-3xl font-bold leading-none tabular-nums text-text-primary">{i.count}</div>
            <div className="mt-1 text-[13px] text-text-secondary">{i.key}</div>
          </div>
        )
      })}
    </div>
  )
}

// Leaderboard: rank, name, count. No bars.
function Leaderboard({ items }) {
  if (!items.length) return <p className="py-10 text-center text-xs text-text-tertiary">Belum ada data</p>
  return (
    <ol className="grid gap-x-10 gap-y-1 sm:grid-cols-2">
      {items.map((i, idx) => (
        <li key={i.key} className="flex items-center gap-3 rounded-lg px-2 py-2 hover:bg-surface-hover">
          <span
            className={cn(
              'flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-xs font-bold',
              idx === 0 ? 'bg-primary text-on-primary' : 'bg-surface-hover text-text-secondary',
            )}
          >
            {idx + 1}
          </span>
          <span className="truncate text-sm font-medium text-text-primary">{i.key}</span>
          <span className="ml-auto rounded-full bg-warning-bg px-2.5 py-0.5 text-xs font-bold tabular-nums text-warning">{i.count}</span>
        </li>
      ))}
    </ol>
  )
}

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

          <Card title="Per status">
            <Pipeline items={a.status} />
          </Card>

          <div className="grid gap-3 lg:grid-cols-3">
            <Card title="Per priority">
              <Donut items={a.priority} />
            </Card>
            <Card title="Per kategori">
              <CategoryTiles items={a.category} />
            </Card>
            <Card title="Per platform">
              <PlatformTiles items={a.platform} />
            </Card>
          </div>

          <Card title="Modul dengan tiket belum selesai terbanyak">
            <Leaderboard items={a.modules} />
          </Card>
        </>
      )}
    </div>
  )
}
