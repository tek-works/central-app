/**
 * The window frame used unless `nativeDecorations`. Dragging and double-click
 * to maximise come from `data-tauri-drag-region`.
 */
import { getCurrentWindow } from '@tauri-apps/api/window'
import { Copy, Minus, Square, X, type LucideIcon } from 'lucide-react'
import { useEffect, useState } from 'react'

import { useAppInfo } from '~/lib/app-info'
import { Mark, Wordmark } from './brand'

const report = (err: unknown) => console.error('[window]', err)

const GRIPS = [
    ['North', 'inset-x-0 top-0 h-1 cursor-ns-resize'],
    ['South', 'inset-x-0 bottom-0 h-1 cursor-ns-resize'],
    ['West', 'inset-y-0 left-0 w-1 cursor-ew-resize'],
    ['East', 'inset-y-0 right-0 w-1 cursor-ew-resize'],
    ['NorthWest', 'top-0 left-0 size-2.5 cursor-nwse-resize'],
    ['NorthEast', 'top-0 right-0 size-2.5 cursor-nesw-resize'],
    ['SouthWest', 'bottom-0 left-0 size-2.5 cursor-nesw-resize'],
    ['SouthEast', 'bottom-0 right-0 size-2.5 cursor-nwse-resize'],
] as const

/** Without OS decorations there is no border to grab (notably on Linux). */
export function ResizeEdges() {
    return GRIPS.map(([direction, position]) => (
        <div
            key={direction}
            aria-hidden
            className={`fixed z-50 ${position}`}
            onMouseDown={(event) => {
                if (event.button !== 0) return
                getCurrentWindow().startResizeDragging(direction).catch(report)
            }}
        />
    ))
}

function Control({
    label,
    icon: Icon,
    onClick,
    danger,
}: {
    label: string
    icon: LucideIcon
    onClick: () => Promise<void>
    danger?: boolean
}) {
    return (
        <button
            type="button"
            aria-label={label}
            title={label}
            onClick={() => void onClick().catch(report)}
            className={`flex w-11 items-center justify-center text-fg-dim -outline-offset-2 transition-colors ${
                danger
                    ? 'hover:bg-danger-strong hover:text-white'
                    : 'hover:bg-surface-3 hover:text-fg'
            }`}
        >
            <Icon aria-hidden className="size-3.5" />
        </button>
    )
}

function useMaximized(): boolean {
    const [maximized, setMaximized] = useState(false)

    useEffect(() => {
        const win = getCurrentWindow()
        let live = true
        const sync = () => {
            win.isMaximized()
                .then((value) => live && setMaximized(value))
                .catch(report)
        }
        sync()
        const unlisten = win.onResized(sync)
        return () => {
            live = false
            unlisten.then((stop) => stop()).catch(report)
        }
    }, [])

    return maximized
}

export function Titlebar() {
    const info = useAppInfo().data
    const maximized = useMaximized()
    const macos = info?.platform === 'macos'

    const controls = (
        <div className="flex items-stretch">
            <Control
                label="Minimise"
                icon={Minus}
                onClick={() => getCurrentWindow().minimize()}
            />
            <Control
                label={maximized ? 'Restore' : 'Maximise'}
                icon={maximized ? Copy : Square}
                onClick={() => getCurrentWindow().toggleMaximize()}
            />
            <Control
                label="Close"
                icon={X}
                danger
                onClick={() => getCurrentWindow().close()}
            />
        </div>
    )

    return (
        <div
            data-tauri-drag-region
            className="flex h-8 shrink-0 items-stretch border-b border-border bg-bg-alt"
        >
            {macos && controls}
            {/* The drag attribute applies to the element hit, so children ignore the pointer. */}
            <div
                data-tauri-drag-region
                className={`flex min-w-0 flex-1 items-center gap-2 px-3 *:pointer-events-none ${macos ? 'justify-end' : ''}`}
            >
                <Mark />
                <Wordmark className="text-xs" />
                {info?.debug && (
                    <span className="truncate rounded bg-accent/15 px-1.5 font-mono text-[0.625rem] text-accent">
                        {info.apiBase.replace(/^https?:\/\//, '')}
                    </span>
                )}
            </div>
            {!macos && controls}
        </div>
    )
}
