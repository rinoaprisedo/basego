import { useForm } from 'react-hook-form'
import { zodResolver } from '@hookform/resolvers/zod'
import { useNavigate } from 'react-router-dom'
import toast from 'react-hot-toast'
import { useMutation } from '@tanstack/react-query'
import Input from '../../components/ui/Input'
import Button from '../../components/ui/Button'
import { login, me } from '../../api/auth'
import { loginSchema } from '../../utils/validation'
import useAuthStore from '../../store/authStore'

function Login() {
  const navigate = useNavigate()
  const setUser = useAuthStore((s) => s.setUser)
  const {
    register,
    handleSubmit,
    formState: { errors },
  } = useForm({ resolver: zodResolver(loginSchema) })

  const mutation = useMutation({
    mutationFn: login,
    onSuccess: async () => {
      try {
        const res = await me()
        setUser(res.data)
      } catch {
        // ignore; guard will redirect if session invalid
      }
      toast.success('Welcome back!')
      navigate('/')
    },
    onError: (err) => {
      toast.error(err.response?.data?.message || 'Login failed')
    },
  })

  return (
    <div>
      <h2 className="text-[22px] font-semibold tracking-[-.02em]">Welcome back</h2>
      <p className="mb-6 mt-3 text-[15px] text-white/60">Sign in to your workspace.</p>
      <form className="flex flex-col gap-5" onSubmit={handleSubmit((data) => mutation.mutate(data))}>
        <Input label="Email" type="email" placeholder="you@example.com" error={errors.email?.message} {...register('email')} />
        <Input label="Password" type="password" placeholder="••••••••" error={errors.password?.message} {...register('password')} />
        <Button type="submit" disabled={mutation.isPending} className="mt-1 h-[48px] w-full rounded-full bg-primary text-[15px] font-medium text-on-primary shadow-[0_10px_30px_-10px_rgb(var(--color-primary-rgb)/0.5)] hover:opacity-90">
          {mutation.isPending ? 'Signing in...' : 'Sign in'}
        </Button>
      </form>
    </div>
  )
}

export default Login
