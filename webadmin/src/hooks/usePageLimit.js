import { useState } from 'react'
import useSettingsStore from '../store/settingsStore'

// Rows-per-page state for a list. The Settings default can be 'auto', in which
// case <Table auto> measures the screen and reports the fitting size through
// onAutoLimit; picking a fixed size in the table switches auto off.
export default function usePageLimit() {
  const [auto, setAuto] = useState(() => useSettingsStore.getState().pageSize === 'auto')
  const [limit, setLimit] = useState(() => {
    const size = useSettingsStore.getState().pageSize
    return size === 'auto' ? 10 : size
  })

  const changeLimit = (l) => {
    if (l === 'auto') {
      setAuto(true)
      return
    }
    setAuto(false)
    setLimit(l)
  }

  return { limit, auto, changeLimit, setLimit }
}
