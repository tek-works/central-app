import { QueryClient } from '@tanstack/react-query'

export const queryClient = new QueryClient({
    defaultOptions: {
        queries: {
            retry: false,
            staleTime: 60_000,
            refetchOnWindowFocus: false,
            // IPC works without a network; do not let the browser's guess pause it.
            networkMode: 'always',
        },
        mutations: { networkMode: 'always' },
    },
})
