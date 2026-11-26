import { useEffect, useRef, useState } from 'react'
import { ChevronDown } from 'lucide-react'
import { cn } from '../../utils/cn'

// Text input with a dropdown of suggestions: pick one, or just type any value.
function Combobox({ label, value, onChange, options, placeholder, required }) {
  const [open, setOpen] = useState(false)
  const ref = useRef(null)

  useEffect(() => {
    if (!open) return
    const close = (e) => !ref.current?.contains(e.target) && setOpen(false)
    document.addEventListener('mousedown', close)
    return () => document.removeEventListener('mousedown', close)
  }, [open])

  const q = value.trim().toLowerCase()
  const shown = options.filter((o) => o.toLowerCase().includes(q) && o !== value)

  return (
    <div className="flex flex-col gap-1" ref={ref}>
      {label && <label className="text-xs font-medium uppercase tracking-[.05em] text-text-secondary">{label}</label>}
      <div className="relative">
        <input
          value={value}
          onChange={(e) => {
            onChange(e.target.value)
            setOpen(true)
          }}
          onFocus={() => setOpen(true)}
          onKeyDown={(e) => e.key === 'Escape' && open && (e.stopPropagation(), setOpen(false))}
          placeholder={placeholder}
          required={required}
          autoComplete="off"
          className="h-[42px] w-full rounded-lg border-[1.5px] border-surface-border bg-field px-3 pr-9 text-sm text-text-primary outline-none transition-colors duration-150 focus:border-primary focus:ring-4 focus:ring-primary/10"
        />
        {options.length > 0 && (
          <button
            type="button"
            tabIndex={-1}
            aria-label="Tampilkan daftar modul"
            onClick={() => setOpen((v) => !v)}
            className="absolute right-0 top-0 flex h-[42px] w-9 items-center justify-center text-text-tertiary hover:text-text-primary"
          >
            <ChevronDown size={16} className={cn('transition-transform', open && 'rotate-180')} />
          </button>
        )}
        {open && shown.length > 0 && (
          <ul className="absolute z-20 mt-1 max-h-48 w-full overflow-y-auto rounded-lg border border-surface-border bg-surface-card py-1 shadow-lg">
            {shown.map((o) => (
              <li key={o}>
                <button
                  type="button"
                  onClick={() => {
                    onChange(o)
                    setOpen(false)
                  }}
                  className="block w-full px-3 py-1.5 text-left text-sm text-text-primary hover:bg-surface-hover"
                >
                  {o}
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  )
}

export default Combobox
