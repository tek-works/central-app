import { Suspense, useContext, useEffect } from 'react'
import { Outlet, useLocation, useNavigate } from 'react-router'

import { useAppInfo } from '~/lib/app-info'
import { useAuth } from '~/lib/auth/context'
import { useDataEvents } from '~/lib/data/queries'
import { events } from '~/lib/ipc/commands'
import { useToolEvents } from '~/lib/tools/queries'
import { useSettings } from '~/lib/settings/context'
import { UpdateContext } from '~/lib/update/context'
import { ErrorBoundary } from './error-boundary'
import { Sidebar } from './sidebar'
import { SignInDialog } from './sign-in-dialog'
import { ResizeEdges, Titlebar } from './titlebar'
import { Loading, Notice } from './ui'
import { UpdateBanner } from './update-banner'

export function Shell() {
    const navigate = useNavigate()
    const { pathname } = useLocation()
    const { settings, error } = useSettings()
    const { starting, pending, failure } = useAuth()
    const platform = useAppInfo().data?.platform
    const modal = starting || !!pending || !!failure
    const framed = !settings.nativeDecorations

    useDataEvents()
    useToolEvents()
    // The tray menu and notification clicks.
    useEffect(() => events.navigate((route) => void navigate(route)), [navigate])
    const updates = useContext(UpdateContext)
    useEffect(
        () =>
            events.checkUpdates(() => {
                void navigate('/account/settings?tab=updates')
                void updates?.check()
            }),
        [navigate, updates]
    )

    return (
        <div className="flex h-full flex-col">
            {framed && <Titlebar />}
            {framed && platform !== 'macos' && <ResizeEdges />}
            <div className="relative flex min-h-0 flex-1">
                <div className="flex min-w-0 flex-1" inert={modal}>
                    <Sidebar />
                    <div className="flex min-w-0 flex-1 flex-col">
                        <UpdateBanner />
                        {error && (
                            <div className="px-4 pt-3">
                                <Notice tone="danger">Settings: {error}</Notice>
                            </div>
                        )}
                        <main className="min-h-0 flex-1">
                            <ErrorBoundary resetKey={pathname}>
                                <Suspense fallback={<Loading />}>
                                    <Outlet />
                                </Suspense>
                            </ErrorBoundary>
                        </main>
                    </div>
                </div>
                {modal && <SignInDialog />}
            </div>
        </div>
    )
}
