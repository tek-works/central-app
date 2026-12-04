import { useQuery } from '@tanstack/react-query'

import { ipc } from './ipc/commands'

export function useAppInfo() {
    return useQuery({ queryKey: ['app-info'], queryFn: ipc.appInfo, staleTime: Infinity })
}
