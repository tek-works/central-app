import {
    Bell,
    CircleUserRound,
    House,
    KeyRound,
    LogIn,
    LogOut,
    PanelLeftClose,
    PanelLeftOpen,
    Server,
    Settings,
    type LucideIcon,
} from 'lucide-react'
import { NavLink } from 'react-router'

import { useAuth } from '~/lib/auth/context'
import { useNotifications } from '~/lib/data/queries'
import { useSettings } from '~/lib/settings/context'
import { tools } from '~/tools/registry'
import { Mark, Wordmark } from './brand'

const ITEM =
    'flex h-8 w-full shrink-0 items-center gap-2.5 rounded-md px-2.5 text-left -outline-offset-2 transition-colors'
const IDLE = 'text-fg-muted hover:bg-surface-2 hover:text-fg'

function Item({
    to,
    icon: Icon,
    label,
    collapsed,
    badge = 0,
}: {
    to: string
    icon: LucideIcon
    label: string
    collapsed: boolean
    /** Unread count. */
    badge?: number
}) {
    return (
        <NavLink
            to={to}
            end={to === '/'}
            title={collapsed ? label : undefined}
            aria-label={badge ? `${label}, ${badge} unread` : label}
            className={({ isActive }) =>
                `${ITEM} relative ${isActive ? 'bg-brand/12 font-semibold text-brand' : IDLE}`
            }
        >
            <Icon aria-hidden className="size-4 shrink-0" />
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

function Heading({ children, collapsed }: { children: string; collapsed: boolean }) {
    if (collapsed)
        return <div aria-hidden className="mx-2 my-1.5 border-t border-border" />
    return (
        <h2 className="px-2.5 pt-3 pb-1 text-[0.625rem] tracking-[0.16em] text-fg-dim uppercase">
            {children}
        </h2>
    )
}

export function Sidebar() {
    const { settings, patch } = useSettings()
    const { signedIn, user, start, signOut, starting, ready } = useAuth()
    const collapsed = settings.sidebarCollapsed
    const unread = useNotifications().data?.unread ?? 0
    const Toggle = collapsed ? PanelLeftOpen : PanelLeftClose
    const toggleLabel = collapsed ? 'Expand sidebar' : 'Collapse sidebar'
    const name = user?.name ?? user?.username ?? user?.email

    return (
        <nav
            aria-label="Main"
            className={`flex shrink-0 flex-col border-r border-border bg-bg-alt p-1.5 transition-[width] duration-150 ${collapsed ? 'w-12' : 'w-52'}`}
        >
            {settings.nativeDecorations && (
                <div className="mb-1 flex h-8 items-center gap-2 px-2.5">
                    <Mark />
                    {!collapsed && <Wordmark />}
                </div>
            )}

            <div className="flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto">
                <Item to="/" icon={House} label="Home" collapsed={collapsed} />
                <Item
                    to="/notifications"
                    icon={Bell}
                    label="Notifications"
                    collapsed={collapsed}
                    badge={unread}
                />
                <Heading collapsed={collapsed}>Tools</Heading>
                {tools.map((tool) => (
                    <Item
                        key={tool.id}
                        to={`/tools/${tool.id}`}
                        icon={tool.icon}
                        label={tool.name}
                        collapsed={collapsed}
                    />
                ))}
                {tools.length === 0 && !collapsed && (
                    <p className="px-2.5 py-1 text-xs text-fg-dim">No tools yet</p>
                )}
            </div>

            <div className="flex shrink-0 flex-col gap-0.5">
                <Heading collapsed={collapsed}>Account</Heading>
                <Item
                    to="/account/services"
                    icon={Server}
                    label="Services"
                    collapsed={collapsed}
                />
                <Item
                    to="/account/licenses"
                    icon={KeyRound}
                    label="Licenses"
                    collapsed={collapsed}
                />
                <Item
                    to="/account/profile"
                    icon={CircleUserRound}
                    label="Profile"
                    collapsed={collapsed}
                />
                <Item
                    to="/account/settings"
                    icon={Settings}
                    label="Settings"
                    collapsed={collapsed}
                />

                <div aria-hidden className="mx-1 my-1 border-t border-border" />

                {signedIn ? (
                    <button
                        type="button"
                        onClick={signOut}
                        title={name ? `Signed in as ${name}` : undefined}
                        aria-label="Sign out"
                        className={`${ITEM} ${IDLE}`}
                    >
                        <LogOut aria-hidden className="size-4 shrink-0" />
                        {!collapsed && <span>Sign out</span>}
                    </button>
                ) : (
                    <button
                        type="button"
                        onClick={start}
                        disabled={!ready || starting}
                        title={collapsed ? 'Sign in' : undefined}
                        aria-label="Sign in"
                        className={`${ITEM} font-semibold text-brand hover:bg-brand/10 disabled:opacity-50`}
                    >
                        <LogIn aria-hidden className="size-4 shrink-0" />
                        {!collapsed && <span>Sign in</span>}
                    </button>
                )}
                <button
                    type="button"
                    onClick={() => patch({ sidebarCollapsed: !collapsed })}
                    title={toggleLabel}
                    aria-label={toggleLabel}
                    aria-expanded={!collapsed}
                    className={`${ITEM} text-fg-dim hover:bg-surface-2 hover:text-fg`}
                >
                    <Toggle aria-hidden className="size-4 shrink-0" />
                    {!collapsed && <span>Collapse</span>}
                </button>
            </div>
        </nav>
    )
}
