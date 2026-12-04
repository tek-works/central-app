import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useCallback, useEffect, useMemo, type ReactNode } from 'react'

import { messageOf } from '../ipc'
import { events, ipc } from '../ipc/commands'
import type { Settings } from '../ipc/schemas'
import { SettingsContext } from './context'
import { applyAppearance } from './theme'

const KEY = ['settings']

/** Used only if `settings_get` fails, so the app is still usable. */
const FALLBACK: Settings = {
    theme: 'dark',
    uiScale: 1,
    reduceMotion: false,
    closeToTray: false,
    startMinimized: false,
    rememberWindow: true,
    nativeDecorations: false,
    alwaysOnTop: false,
    sidebarCollapsed: false,
    sidebarClosedGroups: [],
    autoCheckUpdates: false,
    autoInstallUpdates: false,
    updateChannel: 'stable',
    logging: true,
}

export function SettingsProvider({ children }: { children: ReactNode }) {
    const client = useQueryClient()
    const query = useQuery({
        queryKey: KEY,
        queryFn: ipc.settingsGet,
        staleTime: Infinity,
    })

    // `scope` runs writes one at a time, so an older reply never wins.
    const {
        mutate: write,
        error: writeError,
        reset: clearWriteError,
    } = useMutation({
        mutationKey: KEY,
        scope: { id: 'settings' },
        mutationFn: (run: () => Promise<Settings>) => run(),
        onSuccess: (next) => {
            // Only the last of a burst of writes replaces the optimistic value.
            if (client.isMutating({ mutationKey: KEY }) === 1) {
                client.setQueryData(KEY, next)
            }
        },
        onError: () => client.invalidateQueries({ queryKey: KEY }),
    })

    useEffect(
        () => events.settingsChanged((next) => client.setQueryData(KEY, next)),
        [client]
    )

    const patch = useCallback(
        (change: Partial<Settings>) => {
            client.setQueryData<Settings>(KEY, (old) => old && { ...old, ...change })
            clearWriteError()
            write(() => ipc.settingsPatch(change))
        },
        [client, write, clearWriteError]
    )

    const reset = useCallback(() => write(ipc.settingsReset), [write])

    const settings = query.data ?? (query.isError ? FALLBACK : null)
    const theme = settings?.theme
    const uiScale = settings?.uiScale
    const reduceMotion = settings?.reduceMotion

    useEffect(() => {
        if (theme === undefined || uiScale === undefined || reduceMotion === undefined) {
            return
        }
        const media = window.matchMedia('(prefers-color-scheme: dark)')
        const apply = () =>
            applyAppearance({ theme, uiScale, reduceMotion }, media.matches)
        apply()
        media.addEventListener('change', apply)
        return () => media.removeEventListener('change', apply)
    }, [theme, uiScale, reduceMotion])

    const failed = query.error ?? writeError
    const error = failed ? messageOf(failed) : null
    const value = useMemo(
        () => (settings ? { settings, patch, reset, error } : null),
        [settings, patch, reset, error]
    )

    // Nothing renders until the theme and window frame are known.
    if (!value) return null

    return <SettingsContext.Provider value={value}>{children}</SettingsContext.Provider>
}
