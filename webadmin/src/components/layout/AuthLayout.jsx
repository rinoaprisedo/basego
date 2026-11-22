import { useEffect } from 'react'
import { Outlet } from 'react-router-dom'
import useSettingsStore from '../../store/settingsStore'
import BackendOffline from '../BackendOffline'
import TechBackground from '../auth/TechBackground'

function AuthLayout() {
  const appName = useSettingsStore((s) => s.appName)
  const logo = useSettingsStore((s) => s.logo)
  const backendOnline = useSettingsStore((s) => s.backendOnline)
  const fetchSettings = useSettingsStore((s) => s.fetchSettings)

  useEffect(() => {
    if (backendOnline) return
    const interval = setInterval(fetchSettings, 5000)
    return () => clearInterval(interval)
  }, [backendOnline, fetchSettings])

  if (!backendOnline) return <BackendOffline />

  return (
    <div className="relative flex min-h-screen items-center justify-center px-4">
      <TechBackground />
      <div className="rise relative w-full max-w-[400px] rounded-[28px] border border-white/10 bg-[#1e2322]/90 p-8 shadow-[0_30px_80px_-20px_rgba(0,0,0,0.8)] backdrop-blur-2xl [&_h2]:text-white [&_label]:text-[13px] [&_label]:font-normal [&_label]:normal-case [&_label]:tracking-normal [&_label]:text-white/70 [&_input]:h-[48px] [&_input]:rounded-2xl [&_input]:border [&_input]:border-white/15 [&_input]:bg-white/[0.08] [&_input]:px-[18px] [&_input]:text-[15px] [&_input]:text-white [&_input::placeholder]:text-white/40 [&_input:focus]:border-primary [&_input:focus]:ring-primary/15 [&_input:-webkit-autofill]:[-webkit-text-fill-color:#fff] [&_input:-webkit-autofill]:shadow-[inset_0_0_0_100px_rgba(48,53,52,1)] [&_button[aria-label*=password]]:text-white/60 [&_button[aria-label*=password]:hover]:text-white">
        <div className="mb-7 flex items-center gap-3">
          {logo ? (
            <img src={logo} alt={appName} className="h-9 w-9 rounded-[10px] object-contain" />
          ) : (
            <div className="flex h-9 w-9 items-center justify-center rounded-[10px] bg-primary text-lg font-bold text-on-primary">
              {appName.charAt(0)}
            </div>
          )}
          <h1 className="text-[22px] font-semibold tracking-[-.02em] text-white">{appName}</h1>
        </div>
        <Outlet />
      </div>
    </div>
  )
}

export default AuthLayout
