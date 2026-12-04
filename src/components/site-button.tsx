import { ExternalLink } from 'lucide-react'
import { useState } from 'react'

import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import type { SitePage } from '~/lib/ipc/schemas'
import { Button } from './ui'

/** Opens a page of the website in the system browser. */
export function SiteButton({
    page,
    children,
    variant,
}: {
    page: SitePage
    children: string
    variant?: 'primary' | 'secondary' | 'ghost'
}) {
    const [failed, setFailed] = useState<string | null>(null)

    return (
        <>
            {failed && (
                <span role="alert" className="text-xs text-danger">
                    {failed}
                </span>
            )}
            <Button
                variant={variant}
                icon={ExternalLink}
                onClick={() => {
                    setFailed(null)
                    ipc.openSite(page).catch((err: unknown) => setFailed(messageOf(err)))
                }}
            >
                {children}
            </Button>
        </>
    )
}
