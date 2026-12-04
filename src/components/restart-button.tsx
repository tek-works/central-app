import { RotateCw } from 'lucide-react'
import { useState } from 'react'

import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import { Button } from './ui'

/** A restart the user asks for. (Opted-in automatic installs restart from Rust.) */
export function RestartButton({ label = 'Restart now' }: { label?: string }) {
    const [failed, setFailed] = useState<string | null>(null)

    return (
        <>
            {failed && (
                <span role="alert" className="text-xs text-danger">
                    {failed}
                </span>
            )}
            <Button
                variant="primary"
                icon={RotateCw}
                onClick={() => {
                    setFailed(null)
                    ipc.appRestart().catch((err: unknown) => setFailed(messageOf(err)))
                }}
            >
                {label}
            </Button>
        </>
    )
}
