import { Puzzle, Wrench } from 'lucide-react'
import { useState } from 'react'

/** An installed tool's icon is a data URL; the catalogue's is https. */
export function ToolIcon({
    src,
    addon,
    className = 'size-4',
}: {
    src: string | null
    addon?: boolean
    className?: string
}) {
    const [broken, setBroken] = useState<string | null>(null)
    const usable =
        src && src !== broken && /^(https:\/\/|data:image\/)/.test(src) ? src : null
    const Fallback = addon ? Puzzle : Wrench

    return usable ? (
        <img
            src={usable}
            alt=""
            draggable={false}
            referrerPolicy="no-referrer"
            onError={() => setBroken(usable)}
            className={`shrink-0 rounded object-contain ${className}`}
        />
    ) : (
        <Fallback aria-hidden className={`shrink-0 ${className}`} strokeWidth={1.75} />
    )
}
