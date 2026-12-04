/** Applies the appearance half of the settings to the document. */
import type { Settings } from '../ipc/schemas'

export type Appearance = Pick<Settings, 'theme' | 'uiScale' | 'reduceMotion'>

export function resolveTheme(
    theme: Settings['theme'],
    prefersDark: boolean
): 'dark' | 'light' {
    if (theme === 'system') return prefersDark ? 'dark' : 'light'
    return theme
}

export const clampScale = (scale: number) =>
    Math.round(Math.min(1.5, Math.max(0.8, scale)) * 100) / 100

export function applyAppearance(look: Appearance, prefersDark: boolean): void {
    const root = document.documentElement
    root.dataset.theme = resolveTheme(look.theme, prefersDark)
    root.dataset.reduceMotion = String(look.reduceMotion)
    // Every size in the app is in rem, so this scales the whole UI.
    root.style.fontSize = `${16 * clampScale(look.uiScale)}px`
}
