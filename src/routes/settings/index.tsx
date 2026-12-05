import { RotateCcw } from 'lucide-react'
import { useSearchParams } from 'react-router'

import { ToolUpdates } from '~/components/tool-updates'
import { ConfirmButton, Page } from '~/components/ui'
import { UpdaterSettings } from '~/components/updater-settings'
import { useSettings } from '~/lib/settings/context'
import { About } from './about'
import { Appearance } from './appearance'
import { DataSync } from './data-sync'
import { General } from './general'
import { Logging } from './logging'
import { NotificationSettings } from './notifications'
import { WindowSettings } from './window'

const Updates = () => (
    <>
        <UpdaterSettings />
        <ToolUpdates />
    </>
)

const TABS = [
    { id: 'general', label: 'General', body: General },
    { id: 'notifications', label: 'Notifications', body: NotificationSettings },
    { id: 'data', label: 'Data and sync', body: DataSync },
    { id: 'appearance', label: 'Appearance', body: Appearance },
    { id: 'window', label: 'Window', body: WindowSettings },
    { id: 'updates', label: 'Updates', body: Updates },
    { id: 'logs', label: 'Logs', body: Logging },
    { id: 'about', label: 'About', body: About },
] as const

export function SettingsPage() {
    const { reset } = useSettings()
    const [params, setParams] = useSearchParams()
    const active = TABS.find((tab) => tab.id === params.get('tab')) ?? TABS[0]
    const Body = active.body

    return (
        <Page
            title="Settings"
            actions={
                <ConfirmButton
                    variant="ghost"
                    icon={RotateCcw}
                    confirmLabel="Click again to reset"
                    onConfirm={reset}
                >
                    Reset settings
                </ConfirmButton>
            }
            tabs={
                <nav
                    aria-label="Settings sections"
                    className="flex gap-1 overflow-x-auto px-3"
                >
                    {TABS.map((tab) => (
                        <button
                            key={tab.id}
                            type="button"
                            aria-current={tab === active ? 'page' : undefined}
                            onClick={() => setParams({ tab: tab.id }, { replace: true })}
                            className={`h-8 shrink-0 border-b-2 px-2.5 text-xs font-semibold -outline-offset-2 ${
                                tab === active
                                    ? 'border-brand text-brand'
                                    : 'border-transparent text-fg-muted hover:text-fg'
                            }`}
                        >
                            {tab.label}
                        </button>
                    ))}
                </nav>
            }
        >
            <Body />
        </Page>
    )
}
