// Ready-made color packages: a base (primary) color paired with a sidebar color.
// The first entry is the app default.
export const THEMES = [
  { id: 'neon', name: 'Neon', primary: '#5f9d0b', sidebar: '#161a19', primaryDark: '#c6f24e', sidebarDark: '#161a19' },
  { id: 'default', name: 'Crimson', primary: '#ec4141', sidebar: '#000000' },
  { id: 'ocean', name: 'Ocean', primary: '#2563eb', sidebar: '#0f172a' },
  { id: 'forest', name: 'Forest', primary: '#059669', sidebar: '#0b2b22' },
  { id: 'violet', name: 'Violet', primary: '#7c3aed', sidebar: '#1e1b4b' },
  { id: 'sunset', name: 'Sunset', primary: '#ea580c', sidebar: '#1c1917' },
  { id: 'teal', name: 'Slate Teal', primary: '#0f766e', sidebar: '#1f2d30' },
  { id: 'rose', name: 'Rose Light', primary: '#e11d48', sidebar: '#ffffff' },
  { id: 'sky', name: 'Sky Light', primary: '#2563eb', sidebar: '#ffffff' },
]

// Each theme carries a light-mode and a dark-mode pair; unless a theme says
// otherwise the dark pair is the same as the light one.
export const withDark = (t) => ({ ...t, primaryDark: t.primaryDark ?? t.primary, sidebarDark: t.sidebarDark ?? t.sidebar })

export const DEFAULT_THEME = withDark(THEMES[0])

const same = (a, b) => (a || '').toLowerCase() === (b || '').toLowerCase()

export const findTheme = (c) =>
  THEMES.map(withDark).find(
    (t) => same(t.primary, c.primary) && same(t.sidebar, c.sidebar) && same(t.primaryDark, c.primaryDark) && same(t.sidebarDark, c.sidebarDark),
  )
