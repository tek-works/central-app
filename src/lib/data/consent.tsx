/** Opening the consent prompt and acting on its answer. */
import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'

import { ConsentDialog } from '~/components/consent-dialog'
import { useAuth } from '../auth/context'
import { ipc } from '../ipc/commands'
import { useOverview, useOverviewAction } from './queries'

export function useConsentFlow(onDismiss?: (toolId: string) => void) {
    const { user } = useAuth()
    const account = useOverview().data?.accountId ?? null
    const apply = useOverviewAction()
    const prompt = useMutation({ mutationFn: ipc.syncConsentPrompt })
    const accept = useMutation({
        mutationFn: ipc.syncConsentAccept,
        onSuccess: (next) => {
            prompt.reset()
            apply.mutate(() => Promise.resolve(next))
        },
    })
    const [asking, setAsking] = useState<string | null>(null)

    // A prompt for another account than the one signed in now is void.
    const asked = prompt.data?.accountId === account ? prompt.data : undefined

    return {
        /** The tool whose prompt is being fetched. */
        reviewing: prompt.isPending ? asking : null,
        open: !!asked || prompt.isPending,
        error: prompt.error,
        review: (toolId: string) => {
            setAsking(toolId)
            accept.reset()
            prompt.mutate(toolId)
        },
        dialog: asked ? (
            <ConsentDialog
                prompt={asked}
                account={user?.email ?? user?.username ?? user?.name ?? 'signed in'}
                busy={accept.isPending}
                error={accept.error}
                onCancel={() => {
                    prompt.reset()
                    onDismiss?.(asked.toolId)
                }}
                onAccept={(enabled) =>
                    accept.mutate({
                        toolId: asked.toolId,
                        declarationVersion: asked.declarationVersion,
                        accountId: asked.accountId,
                        enabled,
                    })
                }
            />
        ) : null,
    }
}
