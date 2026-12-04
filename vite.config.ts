import { fileURLToPath } from 'node:url'
import process from 'node:process'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vitest/config'

const windows = process.env.TAURI_ENV_PLATFORM === 'windows'
const debug = !!process.env.TAURI_ENV_DEBUG

export default defineConfig({
    plugins: [react(), tailwindcss()],
    resolve: {
        alias: { '~': fileURLToPath(new URL('./src', import.meta.url)) },
    },
    // Keeps the Rust compiler's output on screen under `tauri dev`.
    clearScreen: false,
    server: {
        port: 1420,
        strictPort: true,
        watch: { ignored: ['**/src-tauri/**'] },
    },
    build: {
        // The oldest webviews Tauri runs on: WebView2 and WKWebView/WebKitGTK.
        target: windows ? 'chrome111' : 'safari16.4',
        // Fonts stay as files so the CSP never needs `data:` for them.
        assetsInlineLimit: 0,
        minify: !debug,
        sourcemap: debug,
    },
    test: {
        include: ['src/**/*.test.ts'],
        environment: 'node',
    },
})
