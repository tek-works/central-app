import { Row, Section, Switch } from '~/components/ui'
import { useSettings } from '~/lib/settings/context'

const OPTIONS = [
    {
        key: 'rememberWindow',
        label: 'Remember window',
        hint: 'Restore size, position and maximised state.',
    },
    {
        key: 'nativeDecorations',
        label: 'Native window frame',
        hint: "Use the operating system's title bar instead of the app's.",
    },
    {
        key: 'alwaysOnTop',
        label: 'Always on top',
        hint: 'Keep the window above other windows.',
    },
    {
        key: 'sidebarCollapsed',
        label: 'Collapsed sidebar',
        hint: 'Show icons only.',
    },
] as const

export function WindowSettings() {
    const { settings, patch } = useSettings()

    return (
        <Section title="Window">
            {OPTIONS.map(({ key, label, hint }) => (
                <Row key={key} label={label} hint={hint}>
                    <Switch
                        label={label}
                        checked={settings[key]}
                        onChange={(value) => patch({ [key]: value })}
                    />
                </Row>
            ))}
        </Section>
    )
}
