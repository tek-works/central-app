import { createContext, useContext } from 'react'

import type { Settings } from '../ipc/schemas'

export type SettingsContextValue = {
    settings: Settings
    patch: (patch: Partial<Settings>) => void
    reset: () => void
    error: string | null
}

export const SettingsContext = createContext<SettingsContextValue | null>(null)

export function useSettings(): SettingsContextValue {
    const value = useContext(SettingsContext)
    if (!value) throw new Error('useSettings needs SettingsProvider')
    return value
}
