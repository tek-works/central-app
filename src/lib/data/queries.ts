import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'

import { events, ipc } from '../ipc/commands'
import type { NotificationList, Overview } from '../ipc/schemas'

export const NOTIFICATIONS = ['notifications']
export const OVERVIEW = ['data', 'overview']

/** Rust says when either changed. Call once, near the root. */
export function useDataEvents() {
    const client = useQueryClient()
    useEffect(
        () =>
            events.notificationsChanged(
                () => void client.invalidateQueries({ queryKey: NOTIFICATIONS })
            ),
        [client]
    )
    useEffect(
        () =>
            events.dataChanged(
                () => void client.invalidateQueries({ queryKey: OVERVIEW })
            ),
        [client]
    )
}

export const useNotifications = () =>
    useQuery({
        queryKey: NOTIFICATIONS,
        queryFn: ipc.notificationsList,
        staleTime: Infinity,
    })

export const useOverview = () =>
    useQuery({
        queryKey: OVERVIEW,
        queryFn: ipc.dataOverview,
        // Counts and coverage move without an event.
        refetchInterval: 30_000,
        staleTime: 0,
    })

/** A command that answers with the new overview. */
export function useOverviewAction() {
    const client = useQueryClient()
    return useMutation({
        mutationFn: (run: () => Promise<Overview>) => run(),
        onSuccess: (next) => client.setQueryData(OVERVIEW, next),
        onError: () => client.invalidateQueries({ queryKey: OVERVIEW }),
    })
}

export function useNotificationsAction() {
    const client = useQueryClient()
    return useMutation({
        mutationFn: (run: () => Promise<NotificationList>) => run(),
        onSuccess: (next) => client.setQueryData(NOTIFICATIONS, next),
    })
}
