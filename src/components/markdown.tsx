/**
 * Catalogue and article text. Raw HTML is dropped, and links are not links:
 * nothing in the app opens a URL taken from content (docs/contract.md). The
 * address stays visible on hover.
 */
import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'

const components: Components = {
    a: ({ href, children }) => (
        <span className="underline decoration-dotted underline-offset-2" title={href}>
            {children}
        </span>
    ),
    img: ({ src, alt }) =>
        typeof src === 'string' && src.startsWith('https://') ? (
            <img src={src} alt={alt ?? ''} loading="lazy" referrerPolicy="no-referrer" />
        ) : (
            <span>{alt}</span>
        ),
    table: ({ children }) => (
        <div className="overflow-x-auto">
            <table>{children}</table>
        </div>
    ),
}

const plugins = [remarkGfm]

export function Markdown({ children }: { children: string }) {
    return (
        <div className="markdown selectable">
            <ReactMarkdown skipHtml remarkPlugins={plugins} components={components}>
                {children}
            </ReactMarkdown>
        </div>
    )
}
