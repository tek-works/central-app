import { RotateCw, TriangleAlert, WifiOff } from 'lucide-react'

import { IpcError, messageOf } from '~/lib/ipc'
import { Button, EmptyState } from './ui'

export function LoadFailure({ error, onRetry }: { error: unknown; onRetry: () => void }) {
    const offline = error instanceof IpcError && error.code === 'network'
    return (
        <div role="alert">
            <EmptyState
                icon={offline ? WifiOff : TriangleAlert}
                title={
                    offline ? 'TekWorks could not be reached' : 'This could not be loaded'
                }
                action={
                    <Button icon={RotateCw} onClick={onRetry}>
                        Try again
                    </Button>
                }
            >
                {offline
                    ? 'Check your connection. Tools you have installed still work.'
                    : messageOf(error)}
            </EmptyState>
        </div>
    )
}
