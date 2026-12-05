import { lazy } from 'react'
import { Route, Routes } from 'react-router'

import { RequireAuth } from './components/require-auth'
import { Shell } from './components/shell'
import { ToolActionsProvider } from './components/tool-actions-provider'
import { AuthProvider } from './lib/auth/provider'
import { SettingsProvider } from './lib/settings/provider'
import { UpdateProvider } from './lib/update/provider'
import { Holdings } from './routes/account/holdings'
import { Profile } from './routes/account/profile'
import { Discover } from './routes/discover'
import { Home } from './routes/home'
import { Notifications } from './routes/notifications'
import { NotFound } from './routes/not-found'
import { ToolPage } from './routes/tool'

// Loaded when wanted: the first two bring the Markdown renderer.
const ArticlePage = lazy(() =>
    import('./routes/discover/article').then((m) => ({ default: m.ArticlePage }))
)
const ToolDetail = lazy(() =>
    import('./routes/discover/tool-detail').then((m) => ({ default: m.ToolDetail }))
)

const ToolSettingsPage = lazy(() =>
    import('./routes/tool-settings').then((m) => ({ default: m.ToolSettingsPage }))
)

const Console = lazy(() =>
    import('./routes/console').then((m) => ({ default: m.Console }))
)
const SettingsPage = lazy(() =>
    import('./routes/settings').then((m) => ({ default: m.SettingsPage }))
)

export function App() {
    return (
        <SettingsProvider>
            <AuthProvider>
                <UpdateProvider>
                    <ToolActionsProvider>
                        <Routes>
                            <Route element={<Shell />}>
                                <Route index element={<Home />} />
                                <Route path="discover" element={<Discover />} />
                                <Route
                                    path="discover/tools/:id"
                                    element={<ToolDetail />}
                                />
                                <Route
                                    path="discover/articles/:slug"
                                    element={<ArticlePage />}
                                />
                                <Route path="notifications" element={<Notifications />} />
                                <Route path="tools/:id" element={<ToolPage />} />
                                <Route
                                    path="tools/:id/settings"
                                    element={<ToolSettingsPage />}
                                />
                                <Route path="console" element={<Console />} />
                                <Route
                                    path="account/services"
                                    element={
                                        <RequireAuth title="Services">
                                            <Holdings key="services" kind="services" />
                                        </RequireAuth>
                                    }
                                />
                                <Route
                                    path="account/licenses"
                                    element={
                                        <RequireAuth title="Licenses">
                                            <Holdings key="licenses" kind="licenses" />
                                        </RequireAuth>
                                    }
                                />
                                <Route
                                    path="account/profile"
                                    element={
                                        <RequireAuth title="Profile">
                                            <Profile />
                                        </RequireAuth>
                                    }
                                />
                                <Route
                                    path="account/settings"
                                    element={<SettingsPage />}
                                />
                                <Route path="*" element={<NotFound />} />
                            </Route>
                        </Routes>
                    </ToolActionsProvider>
                </UpdateProvider>
            </AuthProvider>
        </SettingsProvider>
    )
}
