import { Monitor, Moon, Sun } from 'lucide-react'

import { Row, Section, Segmented, Stepper, Switch } from '~/components/ui'
import { useSettings } from '~/lib/settings/context'
import { clampScale } from '~/lib/settings/theme'

const THEMES = [
    { value: 'dark', label: 'Dark', icon: Moon },
    { value: 'light', label: 'Light', icon: Sun },
    { value: 'system', label: 'System', icon: Monitor },
] as const

export function Appearance() {
    const { settings, patch } = useSettings()

    return (
        <Section title="Appearance">
            <Row label="Theme" hint="System follows your operating system.">
                <Segmented
                    label="Theme"
                    value={settings.theme}
                    options={THEMES}
                    onChange={(theme) => patch({ theme })}
                />
            </Row>
            <Row label="Interface scale">
                <Stepper
                    label="interface scale"
                    value={clampScale(settings.uiScale)}
                    min={0.8}
                    max={1.5}
                    step={0.05}
                    format={(value) => `${Math.round(value * 100)}%`}
                    onChange={(uiScale) => patch({ uiScale })}
                />
            </Row>
            <Row label="Reduce motion" hint="Turn off animations and transitions.">
                <Switch
                    label="Reduce motion"
                    checked={settings.reduceMotion}
                    onChange={(reduceMotion) => patch({ reduceMotion })}
                />
            </Row>
        </Section>
    )
}
