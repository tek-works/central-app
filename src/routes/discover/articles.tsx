import { Newspaper } from 'lucide-react'
import { Link } from 'react-router'

import { LoadFailure } from '~/components/load-failure'
import { Badge, Button, EmptyState, Loading, Notice, Section } from '~/components/ui'
import { formatDate } from '~/lib/format'
import { messageOf } from '~/lib/ipc'
import { useArticles } from '~/lib/tools/queries'

export function Articles() {
    const list = useArticles()
    const articles = list.data?.pages.flatMap((page) => page.items)

    if (!articles) {
        return list.isError ? (
            <LoadFailure error={list.error} onRetry={() => void list.refetch()} />
        ) : (
            <Loading />
        )
    }
    if (articles.length === 0) {
        return (
            <EmptyState icon={Newspaper} title="No articles yet">
                News and guides from TekWorks will appear here.
            </EmptyState>
        )
    }
    return (
        <>
            {list.isError && <Notice tone="danger">{messageOf(list.error)}</Notice>}
            <Section>
                {articles.map((article) => (
                    <Link
                        key={article.slug}
                        to={`/discover/articles/${encodeURIComponent(article.slug)}`}
                        className="flex gap-3 px-3 py-2.5 -outline-offset-2 hover:bg-surface-2"
                    >
                        {article.imageUrl?.startsWith('https://') && (
                            <img
                                src={article.imageUrl}
                                alt=""
                                loading="lazy"
                                referrerPolicy="no-referrer"
                                className="h-16 w-24 shrink-0 rounded-md object-cover"
                            />
                        )}
                        <div className="min-w-0 flex-1">
                            <h2 className="text-[0.8125rem]">{article.title}</h2>
                            <p className="line-clamp-2 text-xs text-fg-muted">
                                {article.summary}
                            </p>
                            <p className="mt-0.5 flex flex-wrap items-center gap-1.5 text-xs text-fg-dim">
                                {article.author} · {formatDate(article.publishedAt)}
                                {article.tags.map((tag) => (
                                    <Badge key={tag}>{tag}</Badge>
                                ))}
                            </p>
                        </div>
                    </Link>
                ))}
            </Section>
            {list.hasNextPage && (
                <Button
                    className="self-center"
                    busy={list.isFetchingNextPage}
                    onClick={() => void list.fetchNextPage()}
                >
                    Load more
                </Button>
            )}
        </>
    )
}
