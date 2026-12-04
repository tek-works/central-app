import {
    Bell,
    CircleUserRound,
    Compass,
    House,
    KeyRound,
    LogIn,
    LogOut,
    PanelLeftClose,
    PanelLeftOpen,
    Server,
    Settings,
    SquareTerminal,
} from 'lucide-react'
import { Link } from 'react-router'

import { useAuth } from '~/lib/auth/context'
import { useNotifications } from '~/lib/data/queries'
import { useSettings } from '~/lib/settings/context'
import { useInstalledTools } from '~/lib/tools/queries'
import { CentralLogo, Mark } from './brand'
import { ErrorBoundary } from './error-boundary'
import { Heading, IDLE, Item, ITEM } from './sidebar-item'
import { SidebarTools } from './sidebar-tools'

export function Sidebar() {
    const { settings, patch } = useSettings()
    const { signedIn, user, start, signOut, starting, ready } = useAuth()
    const collapsed = settings.sidebarCollapsed
    const unread = useNotifications().data?.unread ?? 0
    const installed = useInstalledTools().data
    // Add-ons run inside their target and have no screen to open.
    const tools = installed?.filter((tool) => tool.addonFor === null)
    const Toggle = collapsed ? PanelLeftOpen : PanelLeftClose
    const toggleLabel = collapsed ? 'Expand sidebar' : 'Collapse sidebar'
    const name = user?.name ?? user?.username ?? user?.email
    const centre = collapsed ? 'justify-center px-0' : ''
    // Square, unlike ITEM, which fills the row.
    const square =
        'flex size-8 shrink-0 items-center justify-center rounded-lg transition-colors'
    const collapse = (
        <button
            type="button"
            onClick={() => patch({ sidebarCollapsed: !collapsed })}
            title={toggleLabel}
            aria-label={toggleLabel}
            aria-expanded={!collapsed}
            className={`${square} text-fg-dim hover:bg-surface-2 hover:text-fg`}
        >
            <Toggle aria-hidden className="size-4 shrink-0" strokeWidth={1.75} />
        </button>
    )

    return (
        <nav
            aria-label="Main"
            className={`flex shrink-0 flex-col border-r border-border bg-bg-alt px-2 py-2 transition-[width] duration-150 ${collapsed ? 'w-14' : 'w-60'}`}
        >
            {settings.nativeDecorations && (
                <div
                    className={`mb-2 flex h-8 items-center gap-2 px-2.5 ${collapsed ? 'justify-center' : ''}`}
                >
                    <Mark />
                    {!collapsed && <CentralLogo />}
                </div>
            )}

            <div className="flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto">
                <Item
                    to="/discover"
                    icon={Compass}
                    label="Discover"
                    collapsed={collapsed}
                />
                <Item to="/" icon={House} label="Home" collapsed={collapsed} />
                <Item
                    to="/notifications"
                    icon={Bell}
                    label="Notifications"
                    collapsed={collapsed}
                    badge={unread}
                />
                <Heading collapsed={collapsed}>Tools</Heading>
                <ErrorBoundary fallback={null} resetKey={String(tools?.length)}>
                    <SidebarTools tools={tools ?? []} collapsed={collapsed} />
                </ErrorBoundary>
            </div>

            <div
                className={`flex shrink-0 flex-col gap-0.5 ${collapsed ? 'items-stretch' : 'border-t border-border pt-1'}`}
            >
                <Item
                    to="/console"
                    icon={SquareTerminal}
                    label="Console"
                    collapsed={collapsed}
                />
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

                <div
                    className={`mt-1 flex items-center gap-1 border-t border-border pt-2 ${collapsed ? 'flex-col' : ''}`}
                >
                    {signedIn ? (
                        <>
                            <Link
                                to="/account/profile"
                                title={name ? `Signed in as ${name}` : 'Profile'}
                                aria-label="Your profile"
                                className={`flex min-w-0 items-center gap-2 rounded-lg p-1 hover:bg-surface-2 ${collapsed ? '' : 'flex-1'}`}
                            >
                                <span
                                    aria-hidden
                                    className="flex size-6 shrink-0 items-center justify-center rounded-full bg-brand/15 text-xs font-bold text-brand uppercase"
                                >
                                    {name?.charAt(0) ?? '?'}
                                </span>
                                {!collapsed && (
                                    <span className="truncate text-xs font-medium">
                                        {name}
                                    </span>
                                )}
                            </Link>
                            <button
                                type="button"
                                onClick={signOut}
                                title="Sign out"
                                aria-label="Sign out"
                                className={`${square} ${IDLE}`}
                            >
                                <LogOut
                                    aria-hidden
                                    className="size-4 shrink-0"
                                    strokeWidth={1.75}
                                />
                            </button>
                        </>
                    ) : (
                        <button
                            type="button"
                            onClick={start}
                            disabled={!ready || starting}
                            title={collapsed ? 'Sign in' : undefined}
                            aria-label="Sign in"
                            className={`${ITEM} min-w-0 font-semibold text-brand hover:bg-brand/10 disabled:opacity-50 ${collapsed ? centre : 'flex-1'}`}
                        >
                            <LogIn aria-hidden className="size-4 shrink-0" />
                            {!collapsed && <span>Sign in</span>}
                        </button>
                    )}
                    {collapse}
                </div>
            </div>
        </nav>
    )
}
