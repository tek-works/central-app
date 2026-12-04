/** The Console's commands for the browser mock: a pretend `twc`. */
import { emit } from '@tauri-apps/api/event'

import type { ConsoleResult, ConsoleStatus } from '../lib/ipc/schemas'

const VERSION = '0.1.0'

const HELP = `TekWorks Central from the command line

Usage: twc [OPTIONS] <COMMAND>

Commands:
  login          Sign in through your browser
  logout         Sign out of this command line client
  whoami         Your account and balance
  services       Your services
  licenses       Your licenses
  notifications  Your notifications
  tools          The tool catalogue
  open           Open a page of the website
  help           Print this message or the help of the given subcommand(s)

Options:
      --json     Print JSON
  -h, --help     Print help
  -V, --version  Print version
`

const SERVICES = `PRODUCT            PLAN          STATUS   PAID THROUGH  RENEWS
Web Hosting        Monthly       active   2026-12-25    $15.00
Object Storage     Standard      grace    2026-12-02    $9.00
Managed Monitoring Standard      expired  2026-10-05    no
`

const fail = (code: string, message: string): never => {
    // eslint-disable-next-line @typescript-eslint/only-throw-error -- Rust's error shape
    throw { code, message }
}

const done: ConsoleResult = {
    exitCode: 0,
    cancelled: false,
    timedOut: false,
    truncated: false,
}

export function consoleCommands(
    query: URLSearchParams
): Record<string, (args: Record<string, unknown>) => unknown> {
    let installed = query.has('twc')
    let signedIn = false
    let stop: (() => void) | null = null

    const status = (): ConsoleStatus => ({
        supported: !query.has('noconsole'),
        installed,
        version: installed ? VERSION : null,
    })
    const out = (text: string, stream: 'stdout' | 'stderr' = 'stdout') =>
        emit('console-output', { stream, text })

    const run = async (line: string): Promise<ConsoleResult> => {
        const words = line.trim().split(/\s+/)
        if (words[0] === 'twc') words.shift()

        switch (words[0]) {
            case 'help':
            case '--help':
                await out(HELP)
                return done
            case '--version':
            case '-V':
                await out(`twc ${VERSION}\n`)
                return done
            case 'login': {
                await out(
                    'To sign in, open https://central.tekworks.net/app/authorize?code=KQ7F-M2XD\n' +
                        'and check that the code shown there is KQ7F-M2XD\nWaiting for approval...\n'
                )
                // Until Stop.
                await new Promise<void>((resolve) => (stop = resolve))
                stop = null
                return { ...done, exitCode: null, cancelled: true }
            }
            case 'whoami':
            case 'services':
                if (!signedIn && !query.has('signedIn')) {
                    await out(
                        'error: You are not signed in. Run `twc login`.\n',
                        'stderr'
                    )
                    return { ...done, exitCode: 3 }
                }
                await out(
                    words[0] === 'services'
                        ? SERVICES
                        : 'Jordan Reyes (jreyes)\njordan@example.com\nBalance: $42.50\n'
                )
                return done
            case 'logout':
                signedIn = false
                await out('Signed out.\n')
                return done
            default:
                await out(`error: unrecognized subcommand '${words[0]}'\n`, 'stderr')
                return { ...done, exitCode: 2 }
        }
    }

    return {
        console_status: status,
        console_install: () => {
            if (query.has('norelease')) {
                fail('no_release', 'No release of twc has been published yet.')
            }
            if (query.has('badsig')) {
                fail(
                    'bad_signature',
                    'The download is not signed by TekWorks, so it was not installed.'
                )
            }
            installed = true
            return status()
        },
        console_run: (args) => {
            if (!installed) fail('not_found', 'twc is not installed.')
            if (new TextEncoder().encode(String(args.line)).length > 4096) {
                fail('invalid_request', 'That line is too long.')
            }
            return run(String(args.line))
        },
        console_cancel: () => {
            stop?.()
            return null
        },
    }
}
