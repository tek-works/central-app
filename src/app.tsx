import { Route, Routes } from 'react-router'

import { RequireAuth } from './components/require-auth'
import { Shell } from './components/shell'
import { AuthProvider } from './lib/auth/provider'
import { SettingsProvider } from './lib/settings/provider'
import { UpdateProvider } from './lib/update/provider'
import { Holdings } from './routes/account/holdings'
import { Profile } from './routes/account/profile'
import { Home } from './routes/home'
import { Notifications } from './routes/notifications'
import { NotFound } from './routes/not-found'
import { SettingsPage } from './routes/settings'
import { ToolPage } from './routes/tool'

export function App() {
    return (
        <SettingsProvider>
            <AuthProvider>
                <UpdateProvider>
                    <Routes>
                        <Route element={<Shell />}>
                            <Route index element={<Home />} />
                            <Route path="notifications" element={<Notifications />} />
                            <Route path="tools/:id" element={<ToolPage />} />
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
                            <Route path="account/settings" element={<SettingsPage />} />
                            <Route path="*" element={<NotFound />} />
                        </Route>
                    </Routes>
                </UpdateProvider>
            </AuthProvider>
        </SettingsProvider>
    )
}
