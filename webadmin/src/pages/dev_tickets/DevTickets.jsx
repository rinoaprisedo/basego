import { formatDateTime } from '../../utils/date'
import { useEffect, useMemo, useState } from 'react'
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import toast from 'react-hot-toast'
import { AlertTriangle, FileSpreadsheet, Filter, Paperclip, Plus } from 'lucide-react'
import Table from '../../components/ui/Table'
import Button from '../../components/ui/Button'
import Select from '../../components/ui/Select'
import ConfirmDialog from '../../components/ui/ConfirmDialog'
import FilterPanel from '../../components/ui/FilterPanel'
import { Menubar, MenubarAction, MenubarLabel, MenubarMenu, MenubarSeparator } from '../../components/ui/Menubar'
import usePageLimit from '../../hooks/usePageLimit'
import usePageActions from '../../hooks/usePageActions'
import usePermission from '../../hooks/usePermission'
import useFilters, { compact } from '../../hooks/useFilters'
import useDebouncedValue from '../../hooks/useDebouncedValue'
import { bulkSetTicketStatus, deleteTicket, getTicketMeta, getTickets } from '../../api/devTickets'
import { STATUS_DOT, STATUS_LABEL, plainText } from './ticketUtils'
import { CategoryBadge, Platform, PriorityBadge, StatusBadge } from './TicketBits'
import TicketFormModal from './TicketFormModal'
import TicketDetailModal from './TicketDetailModal'
import ImportModal from './ImportModal'
import ClaudeAccessModal from './ClaudeAccessModal'
import TicketAnalytics from './TicketAnalytics'
import { cn } from '../../utils/cn'

const MENU = 'dev-tickets'
const INITIAL_FILTERS = {
  platform: '',
  role: '',
  priority: '',
  category: '',
  module: '',
}

// Count badge per tab, in the same status colors as the status badges.
const TAB_BADGE = {
  'open,reopen': 'bg-orange-500 text-white',
  in_progress: 'bg-amber-500 text-white',
  need_info: 'bg-yellow-500 text-white',
  done_dev: 'bg-lime-600 text-white',
  deployed: 'bg-green-600 text-white',
  closed: 'bg-emerald-700 text-white',
  on_hold: 'bg-slate-500 text-white',
}

const ANALYTICS = 'analytics'

const TABS = [
  { key: ANALYTICS, label: 'Analitik' },
  { key: '', label: 'Semua' },
  { key: 'open,reopen', label: 'Open' },
  { key: 'in_progress', label: 'In Progress' },
  { key: 'need_info', label: 'Need Info' },
  { key: 'done_dev', label: 'Done Dev' },
  { key: 'deployed', label: 'Ready to Test' },
  { key: 'closed', label: 'Closed' },
  { key: 'on_hold', label: 'On Hold' },
]

function DevTickets() {
  const { canCreate, canEdit, canDelete } = usePermission()
  const queryClient = useQueryClient()
  const [params, setParams] = useSearchParams()
  const [page, setPage] = useState(1)
  const { limit, auto, changeLimit, setLimit } = usePageLimit()
  const [search, setSearch] = useState('')
  const debouncedSearch = useDebouncedValue(search)
  const [sortBy, setSortBy] = useState('number')
  const [sortDir, setSortDir] = useState('desc')
  const [tab, setTab] = useState('')
  const { filters, active, field, apply, reset } = useFilters(INITIAL_FILTERS)
  const [form, setForm] = useState(null) // null | {} (new) | ticket
  const [importing, setImporting] = useState(false)
  // Hidden entry point: the Claude access popup opens at /dev-tickets/claude.
  const navigate = useNavigate()
  const access = useLocation().pathname.replace(/\/+$/, '').endsWith('/claude')
  const [deleting, setDeleting] = useState(null)
  const [selected, setSelected] = useState([])
  const [bulkStatus, setBulkStatus] = useState('')

  // ?t=12 opens a ticket directly, so a ticket link can be shared.
  const openNumber = Number(params.get('t')) || null
  const openTicket = (n) => setParams(n ? { t: String(n) } : {}, { replace: !n })

  useEffect(() => setPage(1), [debouncedSearch, tab, filters])
  useEffect(() => setSelected([]), [tab, filters, debouncedSearch])

  const { data: metaRes } = useQuery({
    queryKey: ['dev-ticket-meta'],
    queryFn: getTicketMeta,
  })
  const meta = metaRes?.data
  const counts = meta?.counts

  const { data, isLoading } = useQuery({
    queryKey: ['dev-tickets', { page, limit, debouncedSearch, sortBy, sortDir, tab, filters }],
    queryFn: () =>
      getTickets(
        compact({
          page,
          limit,
          search: debouncedSearch,
          sort_by: sortBy,
          sort_dir: sortDir,
          status: tab,
          ...filters,
        }),
      ),
    placeholderData: keepPreviousData,
    enabled: tab !== ANALYTICS,
  })

  const deleteMutation = useMutation({
    mutationFn: (n) => deleteTicket(n),
    onSuccess: () => {
      toast.success('Tiket dihapus')
      queryClient.invalidateQueries({ queryKey: ['dev-tickets'] })
      queryClient.invalidateQueries({ queryKey: ['dev-ticket-meta'] })
      setDeleting(null)
      openTicket(null)
    },
    onError: (err) => toast.error(err.response?.data?.message || 'Gagal menghapus'),
  })

  const bulkMutation = useMutation({
    mutationFn: () => bulkSetTicketStatus(selected, bulkStatus),
    onSuccess: (res) => {
      toast.success(`${res.data?.updated ?? selected.length} tiket diubah ke ${STATUS_LABEL[bulkStatus]}`)
      queryClient.invalidateQueries({ queryKey: ['dev-tickets'] })
      queryClient.invalidateQueries({ queryKey: ['dev-ticket-meta'] })
      setSelected([])
      setBulkStatus('')
    },
    onError: (err) => toast.error(err.response?.data?.message || 'Gagal mengubah status'),
  })

  const tabCount = (key) => {
    if (!counts || key === ANALYTICS) return null
    if (!key) return counts.total
    return key.split(',').reduce((n, k) => n + (counts.status[k] || 0), 0)
  }

  const columns = [
    {
      key: 'number',
      label: 'No',
      sortable: true,
      render: (row) => <span className="font-mono text-xs font-semibold text-text-secondary">#{row.number}</span>,
    },
    {
      key: 'reported_on',
      label: 'Tanggal',
      sortable: true,
      render: (row) => <span className="whitespace-nowrap text-text-secondary">{formatDateTime(row.reported_on)}</span>,
    },
    {
      key: 'platform',
      label: 'Platform',
      render: (row) => <Platform platform={row.platform} />,
    },
    {
      key: 'module',
      label: 'Modul',
      sortable: true,
      render: (row) => (
        <div className="w-[36rem] max-w-full">
          <div className="flex flex-wrap items-center gap-2">
            <span className="font-medium">{row.module}</span>
            <CategoryBadge category={row.category} />
          </div>
          <div className="mt-0.5 flex items-start gap-1.5">
            <span className="line-clamp-3 text-text-secondary">{plainText(row.issue)}</span>
            {row.attachments?.length > 0 && (
              <span className="mt-0.5 inline-flex shrink-0 items-center gap-0.5 text-[11px] text-text-tertiary">
                <Paperclip size={11} />
                {row.attachments.length}
              </span>
            )}
          </div>
        </div>
      ),
    },
    {
      key: 'priority',
      label: 'Priority',
      sortable: true,
      render: (row) => <PriorityBadge priority={row.priority} />,
    },
    {
      key: 'status',
      label: 'Status',
      render: (row) => <StatusBadge status={row.status} />,
    },
  ]

  usePageActions(
    useMemo(
      () =>
        tab === ANALYTICS ? null : (
          <Menubar>
            <MenubarLabel>Tiket</MenubarLabel>
            <MenubarSeparator />
            {canCreate(MENU) && <MenubarAction label="Tiket baru" icon={Plus} onClick={() => setForm({})} />}
            {canCreate(MENU) && <MenubarAction label="Import" icon={FileSpreadsheet} onClick={() => setImporting(true)} />}
            <MenubarMenu id="filter" label="Filter" icon={Filter} align="sheet" active={active}>
              {(close) =>
                meta && (
                  <FilterPanel close={close} onApply={apply} onReset={reset}>
                    {[
                      ['platform', 'Platform', meta.platforms],
                      ['role', 'Role', meta.roles],
                      ['priority', 'Priority', meta.priorities],
                      ['category', 'Category', meta.categories],
                      ['module', 'Modul', meta.modules],
                    ].map(([key, label, options]) => (
                      <Select key={key} label={label} {...field(key)}>
                        <option value="">Semua</option>
                        {options.map((o) => (
                          <option key={o}>{o}</option>
                        ))}
                      </Select>
                    ))}
                  </FilterPanel>
                )
              }
            </MenubarMenu>
          </Menubar>
        ),
      [tab, canCreate, meta, active, field, apply, reset],
    ),
  )

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center gap-2">
        <div className="flex gap-1 overflow-x-auto rounded-lg border border-surface-border bg-surface-card p-1 [scrollbar-width:none]">
          {TABS.map((t) => {
            const n = tabCount(t.key)
            const single = t.key && t.key !== ANALYTICS && !t.key.includes(',')
            return (
              <button
                key={t.key || 'all'}
                onClick={() => setTab(t.key)}
                className={cn(
                  'inline-flex items-center gap-1.5 whitespace-nowrap rounded-md px-3 py-1.5 text-[13px] font-medium transition-colors',
                  tab === t.key ? 'bg-primary text-on-primary' : 'text-text-secondary hover:bg-surface-hover',
                )}
              >
                {single && <span className={cn('h-1.5 w-1.5 rounded-full', tab === t.key ? 'bg-white' : STATUS_DOT[t.key])} />}
                {t.label}
                {n != null && (
                  <span
                    className={cn(
                      'min-w-[22px] rounded-full px-1.5 py-0.5 text-center text-xs font-bold leading-none',
                      tab === t.key
                        ? 'bg-white text-primary'
                        : n === 0
                          ? 'bg-surface-hover font-medium text-text-tertiary'
                          : TAB_BADGE[t.key] || 'bg-primary/15 text-primary',
                    )}
                  >
                    {n}
                  </span>
                )}
              </button>
            )
          })}
        </div>
        {counts?.open_high > 0 && (
          <span className="inline-flex items-center gap-1.5 rounded-md bg-danger-bg px-3 py-1.5 text-xs font-medium text-danger">
            <AlertTriangle size={13} /> {counts.open_high} tiket High/Critical belum selesai
          </span>
        )}
      </div>

      {tab === ANALYTICS ? (
        <TicketAnalytics />
      ) : (
        <>
          {selected.length > 0 && canEdit(MENU) && (
            <div className="flex flex-wrap items-center gap-2 rounded-lg border border-primary/30 bg-primary/5 px-4 py-2 text-[13px]">
              <span className="font-medium">{selected.length} tiket dipilih</span>
              <div className="w-44">
                <Select compact aria-label="Status baru" value={bulkStatus} onChange={(e) => setBulkStatus(e.target.value)}>
                  <option value="">Ubah status ke…</option>
                  {Object.entries(STATUS_LABEL).map(([k, v]) => (
                    <option key={k} value={k}>
                      {v}
                    </option>
                  ))}
                </Select>
              </div>
              <Button onClick={() => bulkMutation.mutate()} disabled={!bulkStatus || bulkMutation.isPending}>
                Terapkan
              </Button>
              <button className="text-text-secondary hover:underline" onClick={() => setSelected([])}>
                Batal
              </button>
            </div>
          )}
          <Table
            selectedKeys={canEdit(MENU) ? selected : undefined}
            onSelectionChange={canEdit(MENU) ? setSelected : undefined}
            rowKey={(row) => row.number}
            columns={columns}
            data={data?.data || []}
            loading={isLoading}
            search={search}
            onSearchChange={setSearch}
            sortBy={sortBy}
            sortDir={sortDir}
            onSortChange={(key, dir) => {
              setSortBy(key)
              setSortDir(dir)
            }}
            page={page}
            limit={limit}
            auto={auto}
            onAutoLimit={setLimit}
            total={data?.meta?.total || 0}
            onPageChange={setPage}
            onLimitChange={(l) => {
              changeLimit(l)
              setPage(1)
            }}
            onRowClick={(row) => openTicket(row.number)}
          />
        </>
      )}

      <TicketDetailModal
        number={openNumber}
        onClose={() => openTicket(null)}
        meta={meta}
        canEdit={canEdit(MENU)}
        canDelete={canDelete(MENU)}
        onEdit={(t) => setForm(t)}
        onDelete={(t) => setDeleting(t)}
      />
      <TicketFormModal
        open={!!form}
        onClose={() => setForm(null)}
        ticket={form?.number ? form : null}
        meta={meta}
        onSaved={(t) => !form?.number && openTicket(t.number)}
      />
      <ImportModal open={importing} onClose={() => setImporting(false)} meta={meta} />
      <ClaudeAccessModal open={access} onClose={() => navigate('/dev-tickets')} canEdit={canEdit(MENU)} />
      <ConfirmDialog
        open={!!deleting}
        onClose={() => setDeleting(null)}
        onConfirm={() => deleteMutation.mutate(deleting.number)}
        title={deleting ? `Hapus tiket #${deleting.number}?` : ''}
        message="Tiket dan timeline-nya akan dihapus."
        loading={deleteMutation.isPending}
      />
    </div>
  )
}

export default DevTickets
