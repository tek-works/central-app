import { useInfiniteQuery, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'

import { useAuth } from '../auth/context'
import { IpcError } from '../ipc'
import { ipc } from '../ipc/commands'

export type HoldingKind = 'services' | 'licenses'

/** A refused session means Rust's view changed; ask it again. */
function useRecheckOnUnauthorized(error: unknown) {
    const client = useQueryClient()
    useEffect(() => {
        if (error instanceof IpcError && error.code === 'unauthorized') {
            void client.invalidateQueries({ queryKey: ['auth'] })
        }
    }, [error, client])
}

export function useMe() {
    const { user } = useAuth()
    const query = useQuery({
        queryKey: ['account', user?.id, 'me'],
        queryFn: ipc.accountMe,
        enabled: !!user,
        refetchOnMount: 'always',
    })
    useRecheckOnUnauthorized(query.error)
    return query
}

export function useHoldings(kind: HoldingKind) {
    const { user } = useAuth()
    const fetchPage = kind === 'services' ? ipc.accountServices : ipc.accountLicenses
    const query = useInfiniteQuery({
        queryKey: ['account', user?.id, kind],
        queryFn: ({ pageParam }) => fetchPage(pageParam),
        initialPageParam: null as string | null,
        getNextPageParam: (last) => last.nextCursor ?? undefined,
        enabled: !!user,
    })
    useRecheckOnUnauthorized(query.error)
    return query
}
