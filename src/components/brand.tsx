export function Mark({ className = 'size-4' }: { className?: string }) {
    return (
        <img
            src="/mark.png"
            alt=""
            draggable={false}
            className={`shrink-0 ${className}`}
        />
    )
}

/** The wordmark as text, so it reads on both themes. */
export function Wordmark({ className = '' }: { className?: string }) {
    return (
        <span className={`font-wordmark font-bold tracking-wide ${className}`}>
            <span className="text-brand">T</span>ek<span className="text-brand">W</span>
            orks
        </span>
    )
}
