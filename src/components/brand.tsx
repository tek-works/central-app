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

/** The slanted CENTRAL bar of the brand sheet, set beside the mark. */
export function CentralLogo() {
    return (
        <span
            role="img"
            aria-label="TekWorks Central"
            className="inline-block shrink-0 -skew-x-12 bg-brand px-2 font-wordmark text-[0.625rem] leading-4 font-bold text-on-brand"
        >
            <span
                aria-hidden
                className="inline-block skew-x-12 pl-[0.3em] tracking-[0.3em] uppercase"
            >
                Central
            </span>
        </span>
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
