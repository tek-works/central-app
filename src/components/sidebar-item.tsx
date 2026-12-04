import type { LucideIcon } from 'lucide-react'
import { NavLink } from 'react-router'

import { ToolIcon } from './tool-icon'

export const ITEM =
    'group relative flex h-8 w-full shrink-0 items-center gap-2.5 rounded-lg px-2.5 text-left -outline-offset-2 transition-colors'
export const IDLE = 'text-fg-muted hover:bg-surface-2/70 hover:text-fg'
/** The lit bar down the left edge of the current page. */
const ACTIVE =
    'bg-brand/10 font-semibold text-brand before:absolute before:inset-y-1.5 before:left-0 before:w-0.5 before:rounded-full before:bg-brand'

export function Item({
    to,
    icon: Icon,
    label,
    collapsed,
    badge = 0,
    dimmed,
    image,
    hint,
}: {
    to: string
    icon: LucideIcon
    label: string
    collapsed: boolean
    /** Unread count. */
    badge?: number
    /** Installed but not usable now. */
    dimmed?: boolean
    /** Replaces the icon when the tool has its own. */
    image?: string | null
    /** Said after the name in the narrow rail's tooltip. */
    hint?: string
}) {
    const off = dimmed ? ' (off)' : ''

    return (
        <NavLink
            to={to}
            end={to === '/'}
            title={
                collapsed
                    ? `${label}${off}${hint ? ` · ${hint}` : ''}`
                    : dimmed
                      ? `${label}${off}`
                      : undefined
            }
            aria-label={
                badge ? `${label}, ${badge} unread` : dimmed ? `${label}, off` : label
            }
            className={({ isActive }) =>
                `${ITEM} ${collapsed ? 'justify-center px-0' : ''} ${dimmed ? 'opacity-50' : ''} ${isActive ? ACTIVE : IDLE}`
            }
        >
            {image ? (
                <ToolIcon src={image} />
            ) : (
                <Icon aria-hidden className="size-4 shrink-0" strokeWidth={1.75} />
            )}
            {!collapsed && <span className="truncate">{label}</span>}
            {badge > 0 && (
                <span
                    aria-hidden
                    className={`rounded-full bg-brand text-[0.625rem] font-bold text-on-brand ${
                        collapsed
                            ? 'absolute top-1 right-1.5 size-2'
                            : 'ml-auto min-w-4 px-1 text-center'
                    }`}
                >
                    {!collapsed && (badge > 99 ? '99+' : badge)}
                </span>
            )}
        </NavLink>
    )
}

export function Heading({
    children,
    collapsed,
}: {
    children: string
    collapsed: boolean
}) {
    if (collapsed) return <div aria-hidden className="mx-2 my-2 border-t border-border" />
    return (
        <h2 className="px-2.5 pt-4 pb-1.5 text-[0.625rem] font-semibold tracking-[0.18em] text-fg-dim uppercase">
            {children}
        </h2>
    )
}
