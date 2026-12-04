/** The app's controls. Compact, desktop sizes, all in rem. */
import { LoaderCircle, Minus, Plus, TriangleAlert, type LucideIcon } from 'lucide-react'
import { useEffect, useState, type ButtonHTMLAttributes, type ReactNode } from 'react'

const VARIANTS = {
    primary: 'bg-brand text-on-brand hover:bg-brand-hover',
    secondary:
        'border border-border bg-surface-2 hover:border-border-strong hover:bg-surface-3',
    ghost: 'text-fg-muted hover:bg-surface-2 hover:text-fg',
    danger: 'border border-danger/40 text-danger hover:bg-danger/10',
}

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & {
    variant?: keyof typeof VARIANTS
    icon?: LucideIcon
    busy?: boolean
}

export function Button({
    variant = 'secondary',
    icon: Icon,
    busy,
    children,
    className = '',
    disabled,
    ...rest
}: ButtonProps) {
    return (
        <button
            type="button"
            disabled={disabled || busy}
            className={`inline-flex h-7 shrink-0 items-center justify-center gap-1.5 rounded-md ${children ? 'px-2.5' : 'w-7'} text-xs font-semibold whitespace-nowrap transition-colors disabled:pointer-events-none disabled:opacity-50 ${VARIANTS[variant]} ${className}`}
            {...rest}
        >
            {busy ? (
                <LoaderCircle aria-hidden className="size-3.5 animate-spin" />
            ) : (
                Icon && <Icon aria-hidden className="size-3.5" />
            )}
            {children}
        </button>
    )
}

/** A destructive button that asks for a second click. */
export function ConfirmButton({
    onConfirm,
    confirmLabel,
    children,
    ...rest
}: Omit<ButtonProps, 'onClick'> & { onConfirm: () => void; confirmLabel: string }) {
    const [armed, setArmed] = useState(false)

    useEffect(() => {
        if (!armed) return
        const timer = setTimeout(() => setArmed(false), 4000)
        return () => clearTimeout(timer)
    }, [armed])

    return (
        <Button
            {...rest}
            variant={armed ? 'danger' : (rest.variant ?? 'secondary')}
            onClick={() => {
                if (armed) onConfirm()
                setArmed(!armed)
            }}
        >
            {armed ? confirmLabel : children}
        </Button>
    )
}

export function Switch({
    checked,
    onChange,
    label,
    disabled,
}: {
    checked: boolean
    onChange: (next: boolean) => void
    label: string
    disabled?: boolean
}) {
    return (
        <button
            type="button"
            role="switch"
            aria-checked={checked}
            aria-label={label}
            disabled={disabled}
            onClick={() => onChange(!checked)}
            className={`relative h-[1.125rem] w-8 shrink-0 rounded-full transition-colors disabled:opacity-50 ${checked ? 'bg-brand' : 'bg-border-strong'}`}
        >
            <span
                className={`absolute top-0.5 left-0.5 size-3.5 rounded-full shadow transition-transform ${checked ? 'translate-x-3.5 bg-on-brand' : 'bg-white'}`}
            />
        </button>
    )
}

export function Segmented<T extends string>({
    value,
    options,
    onChange,
    label,
}: {
    value: T
    options: readonly { value: T; label: string; icon?: LucideIcon }[]
    onChange: (next: T) => void
    label: string
}) {
    return (
        <div
            role="group"
            aria-label={label}
            className="inline-flex shrink-0 gap-0.5 rounded-md border border-border bg-bg-alt p-0.5"
        >
            {options.map(({ value: option, label: text, icon: Icon }) => (
                <button
                    key={option}
                    type="button"
                    aria-pressed={option === value}
                    onClick={() => onChange(option)}
                    className={`inline-flex h-6 items-center gap-1.5 rounded px-2.5 text-xs font-medium transition-colors ${
                        option === value
                            ? 'bg-surface-3 text-brand'
                            : 'text-fg-muted hover:text-fg'
                    }`}
                >
                    {Icon && <Icon aria-hidden className="size-3.5" />}
                    {text}
                </button>
            ))}
        </div>
    )
}

export function Stepper({
    value,
    min,
    max,
    step,
    format,
    onChange,
    label,
}: {
    value: number
    min: number
    max: number
    step: number
    format: (value: number) => string
    onChange: (next: number) => void
    label: string
}) {
    const move = (by: number) =>
        onChange(Math.round(Math.min(max, Math.max(min, value + by)) * 100) / 100)

    return (
        <div role="group" aria-label={label} className="inline-flex items-center gap-1">
            <Button
                aria-label={`Decrease ${label}`}
                icon={Minus}
                disabled={value <= min}
                onClick={() => move(-step)}
            />
            <output className="w-12 text-center text-xs font-semibold tabular-nums">
                {format(value)}
            </output>
            <Button
                aria-label={`Increase ${label}`}
                icon={Plus}
                disabled={value >= max}
                onClick={() => move(step)}
            />
        </div>
    )
}

export type Tone = 'brand' | 'success' | 'warning' | 'danger' | 'muted'

const TONES: Record<Tone, string> = {
    brand: 'bg-brand/12 text-brand',
    success: 'bg-success/12 text-success',
    warning: 'bg-accent/15 text-accent',
    danger: 'bg-danger/12 text-danger',
    muted: 'bg-surface-3 text-fg-muted',
}

export function Badge({
    tone = 'muted',
    children,
}: {
    tone?: Tone
    children: ReactNode
}) {
    return (
        <span
            className={`inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-px text-[0.625rem] font-semibold tracking-wide uppercase ${TONES[tone]}`}
        >
            {children}
        </span>
    )
}

/** A screen: fixed header with actions, scrolling body. */
export function Page({
    title,
    actions,
    tabs,
    children,
}: {
    title: string
    actions?: ReactNode
    tabs?: ReactNode
    children: ReactNode
}) {
    return (
        <div className="flex h-full min-h-0 flex-col">
            <header className="shrink-0 border-b border-border">
                <div className="flex h-11 items-center gap-2 px-4">
                    <h1 className="mr-auto truncate text-[0.9375rem]">{title}</h1>
                    {actions}
                </div>
                {tabs}
            </header>
            <div className="min-h-0 flex-1 overflow-y-auto">
                <div className="flex max-w-4xl flex-col gap-4 p-4">{children}</div>
            </div>
        </div>
    )
}

export function Section({
    title,
    actions,
    children,
}: {
    title?: string
    actions?: ReactNode
    children: ReactNode
}) {
    return (
        <section className="flex flex-col gap-1.5">
            {(title || actions) && (
                <div className="flex min-h-6 items-center gap-2">
                    <h2 className="mr-auto text-[0.6875rem] tracking-[0.14em] text-fg-dim uppercase">
                        {title}
                    </h2>
                    {actions}
                </div>
            )}
            <div className="divide-y divide-border overflow-hidden rounded-lg border border-border bg-surface">
                {children}
            </div>
        </section>
    )
}

export function Row({
    label,
    hint,
    children,
}: {
    label: ReactNode
    hint?: ReactNode
    children?: ReactNode
}) {
    return (
        <div className="flex min-h-11 flex-wrap items-center gap-x-4 gap-y-1.5 px-3 py-2">
            <div className="min-w-40 flex-1">
                <div className="font-medium">{label}</div>
                {hint && <div className="text-xs text-fg-dim">{hint}</div>}
            </div>
            {children}
        </div>
    )
}

export function Notice({
    tone,
    children,
    action,
}: {
    tone: 'warning' | 'danger'
    children: ReactNode
    action?: ReactNode
}) {
    return (
        <div
            role={tone === 'danger' ? 'alert' : 'status'}
            className={`flex items-center gap-2 rounded-lg border px-3 py-2 text-xs ${
                tone === 'danger'
                    ? 'border-danger/30 bg-danger/8 text-danger'
                    : 'border-accent/30 bg-accent/8 text-accent'
            }`}
        >
            <TriangleAlert aria-hidden className="size-3.5 shrink-0" />
            <div className="selectable min-w-0 flex-1 break-words">{children}</div>
            {action}
        </div>
    )
}

export function EmptyState({
    icon: Icon,
    title,
    children,
    action,
}: {
    icon: LucideIcon
    title: string
    children?: ReactNode
    action?: ReactNode
}) {
    return (
        <div className="flex flex-col items-center gap-2 rounded-lg border border-dashed border-border-strong px-6 py-10 text-center">
            <Icon aria-hidden className="size-7 text-fg-dim" strokeWidth={1.5} />
            <h2 className="text-sm">{title}</h2>
            {children && <p className="max-w-sm text-xs text-fg-dim">{children}</p>}
            {action && <div className="mt-2 flex gap-2">{action}</div>}
        </div>
    )
}

export function Loading({ label = 'Loading…' }: { label?: string }) {
    return (
        <div
            role="status"
            className="flex items-center justify-center gap-2 py-10 text-xs text-fg-dim"
        >
            <LoaderCircle aria-hidden className="size-4 animate-spin" />
            {label}
        </div>
    )
}
