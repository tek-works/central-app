import { Download, X } from 'lucide-react'
import { Link } from 'react-router'

import { useAppInfo } from '~/lib/app-info'
import { useUpdates } from '~/lib/update/context'
import { bannerFor } from '~/lib/update/controller'
import { RestartButton } from './restart-button'
import { Button } from './ui'

/** Shown only when there is something to say. Check failures stay in Settings. */
export function UpdateBanner() {
    const updates = useUpdates()
    const behaviour = useAppInfo().data?.updateBehaviour
    const banner = bannerFor(updates)
    if (banner.kind === 'none') return null

    const { status, install, dismiss } = updates
    const percent =
        'percent' in banner && banner.percent !== null ? ` ${banner.percent}%` : ''
    const password =
        behaviour === 'password'
            ? ' You will be asked for the administrator password.'
            : ''
    const windows = behaviour === 'onRestart'

    return (
        <div
            role="status"
            className="flex shrink-0 flex-wrap items-center gap-2 border-b border-brand/25 bg-brand/8 px-4 py-1.5 text-xs"
        >
            <Download aria-hidden className="size-3.5 shrink-0 text-brand" />
            <p className="mr-auto min-w-0">
                {banner.kind === 'auto' &&
                    `Updating to version ${banner.version}.${percent} TekWorks Central restarts by itself when ready.${password}`}
                {banner.kind === 'installing' &&
                    `${windows ? 'Downloading' : 'Installing'} version ${banner.version}…${percent}${password}`}
                {banner.kind === 'ready' &&
                    (windows
                        ? `Version ${banner.version} is downloaded. It installs when you restart.`
                        : `Version ${banner.version} is installed. Restart to finish.`)}
                {banner.kind === 'failed' && (
                    <span className="text-danger">
                        {banner.message
                            ? `Could not install ${banner.version}: ${banner.message}`
                            : `The automatic update to ${banner.version} did not take effect.`}
                    </span>
                )}
                {banner.kind === 'available' && (
                    <>
                        Version {banner.version} is available.
                        {!status?.canInstall && status?.reason && (
                            <span className="text-fg-dim"> {status.reason}</span>
                        )}
                    </>
                )}
            </p>
            <Link
                to="/account/settings?tab=updates"
                className="px-1 font-semibold text-brand hover:underline"
            >
                Release notes
            </Link>
            {banner.kind === 'ready' && (
                <RestartButton label={windows ? 'Restart to install' : 'Restart now'} />
            )}
            {(banner.kind === 'available' || banner.kind === 'failed') &&
                status?.canInstall && (
                    <Button variant="primary" onClick={install}>
                        {banner.kind === 'failed' ? 'Retry' : 'Install'}
                    </Button>
                )}
            {banner.kind !== 'auto' && banner.kind !== 'installing' && (
                <Button variant="ghost" icon={X} aria-label="Dismiss" onClick={dismiss} />
            )}
        </div>
    )
}
