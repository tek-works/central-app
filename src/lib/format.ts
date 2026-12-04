/** Display formatting, in the user's locale. */

export function formatCents(cents: number, locale?: string): string {
    // Balances are held in USD only.
    return new Intl.NumberFormat(locale, { style: 'currency', currency: 'USD' }).format(
        cents / 100
    )
}

function format(
    iso: string | null,
    options: Intl.DateTimeFormatOptions,
    locale?: string
) {
    if (!iso) return '—'
    const date = new Date(iso)
    if (Number.isNaN(date.getTime())) return '—'
    return new Intl.DateTimeFormat(locale, options).format(date)
}

export const formatDate = (iso: string | null, locale?: string) =>
    format(iso, { dateStyle: 'medium' }, locale)

export const formatDateTime = (iso: string | null, locale?: string) =>
    format(iso, { dateStyle: 'medium', timeStyle: 'short' }, locale)

export function formatTerm(
    unit: 'MONTH' | 'YEAR' | null,
    count: number | null
): string | null {
    if (!unit) return null
    const n = count ?? 1
    const word = unit === 'MONTH' ? 'month' : 'year'
    if (n === 1) return unit === 'MONTH' ? 'Monthly' : 'Yearly'
    return `Every ${n} ${word}s`
}
