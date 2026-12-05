import { useInfiniteQuery, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'

import { useAuth } from '../auth/context'
import { OVERVIEW } from '../data/queries'
import { events, ipc } from '../ipc/commands'
import type { InstalledTool } from '../ipc/schemas'

export const INSTALLED = ['tools', 'installed']
/** Every catalogue key starts with this: what is installed is part of each answer. */
export const DISCOVER = ['discover']

export const useInstalledTools = () =>
    useQuery({ queryKey: INSTALLED, queryFn: ipc.toolsInstalled, staleTime: Infinity })

export function useToolsChanged() {
    const client = useQueryClient()
    return (installed?: InstalledTool[]) => {
        if (installed) client.setQueryData(INSTALLED, installed)
        else void client.invalidateQueries({ queryKey: INSTALLED })
        void client.invalidateQueries({ queryKey: DISCOVER })
        void client.invalidateQueries({ queryKey: OVERVIEW })
    }
}

/** Call once, near the root. */
export function useToolEvents() {
    const changed = useToolsChanged()
    const client = useQueryClient()
    const { user } = useAuth()

    useEffect(
        () =>
            events.toolsChanged(() => {
                void client.invalidateQueries({ queryKey: INSTALLED })
                void client.invalidateQueries({ queryKey: DISCOVER })
            }),
        [client]
    )

    // A tool may change its monitors many times in a row: read once for them.
    useEffect(() => {
        let waiting: number | undefined
        const stop = events.toolMonitorsChanged(() => {
            waiting ??= window.setTimeout(() => {
                waiting = undefined
                void client.invalidateQueries({ queryKey: INSTALLED })
            }, 500)
        })
        return () => {
            stop()
            clearTimeout(waiting)
        }
    }, [client])

    // Access and updates, once per start and per account. Quiet when offline:
    // what is installed keeps working.
    const checked = useQuery({
        queryKey: ['tools', 'check', user?.id ?? null],
        queryFn: () => ipc.toolsCheckUpdates(false),
        staleTime: Infinity,
        gcTime: Infinity,
    })
    useEffect(() => {
        if (checked.data) changed(checked.data)
        // Only a new answer, not a new function.
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [checked.data])
}

export const toolSettingsKey = (toolId: string) => ['tools', 'settings', toolId]

/** Read again whenever the engine starts, stops or fails. */
export function useToolSettings(toolId: string, enabled = true) {
    const client = useQueryClient()
    useEffect(
        () =>
            events.toolEngineChanged((changed) => {
                if (changed.toolId !== toolId) return
                void client.invalidateQueries({ queryKey: toolSettingsKey(toolId) })
            }),
        [client, toolId]
    )
    return useQuery({
        queryKey: toolSettingsKey(toolId),
        queryFn: () => ipc.toolSettingsGet(toolId),
        enabled,
    })
}

export function useDiscoverTools(query: string | null) {
    const { user } = useAuth()
    return useInfiniteQuery({
        queryKey: [...DISCOVER, user?.id ?? null, 'tools', query],
        queryFn: ({ pageParam }) => ipc.discoverTools(pageParam, query),
        initialPageParam: null as string | null,
        getNextPageParam: (last) => last.nextCursor ?? undefined,
    })
}

export function useDiscoverTool(toolId: string) {
    const { user } = useAuth()
    return useQuery({
        queryKey: [...DISCOVER, user?.id ?? null, 'tool', toolId],
        queryFn: () => ipc.discoverTool(toolId),
    })
}

export const useArticles = () =>
    useInfiniteQuery({
        queryKey: ['articles'],
        queryFn: ({ pageParam }) => ipc.discoverArticles(pageParam),
        initialPageParam: null as string | null,
        getNextPageParam: (last) => last.nextCursor ?? undefined,
    })

export const useArticle = (slug: string) =>
    useQuery({
        queryKey: ['article', slug],
        queryFn: () => ipc.discoverArticle(slug),
    })
