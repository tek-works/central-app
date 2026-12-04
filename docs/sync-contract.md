# Web sync and notifications contract

Extends [contract.md](contract.md) (same base URL, bearer auth, error shape, rules). Data is local by default. Nothing leaves the device unless the member turned it on for that tool and that data type.

## Terms

- **deviceId**: random UUID the app creates once and keeps locally. It survives signing out. Always scoped to the member on the server.
- **toolId**: `^[a-z0-9][a-z0-9-]{1,47}$`, and not `heartbeat` (reserved).
- **data type**: `{ id: same pattern, name: 1..60, description: 1..300 }`. The description says in plain words exactly what is sent. The id `alerts` is reserved for alert delivery.
- **declarationVersion**: positive integer. A tool raises it whenever what it sends changes; the member must consent again.

## API (`/api/app/v1`, bearer)

`Source` = `{ deviceId, deviceName, toolId, toolName, declarationVersion, dataTypes: DataType[], enabled: string[], recordCount: integer, consentedAt: string|null, lastSeenAt: string|null }`

| Method, path | Body / query | Response |
| --- | --- | --- |
| `GET /sync?deviceId=` | | `{ sources: Source[], retentionDays: integer }` |
| `PUT /sync/{toolId}` | `{ deviceId, deviceName: 1..64, toolName: 1..60, declarationVersion, dataTypes: DataType[1..20], enabled: string[] (subset of dataTypes ids), heartbeatSec: integer 60..86400 \| null }` | `Source`. This records consent and is sent only on an explicit member action. Empty `enabled` = off, stored data kept. |
| `DELETE /sync/{toolId}?deviceId=` | | `{ ok: true }`; removes consent and all stored data of that tool on that device |
| `POST /sync/{toolId}/records` | `{ deviceId, declarationVersion, dataType, records: [{ id: uuid, time: ISO, series: string 0..120, data: object (<= 4 KiB serialised) }] (1..500) }`, body <= 1 MiB | `{ accepted: integer }`. Idempotent by record id. |
| `POST /sync/{toolId}/alerts` | `{ deviceId, declarationVersion, alerts: [{ id: uuid, time, severity: "info"\|"warning"\|"critical", title: 1..120, message: 0..500 }] (1..50) }` | `{ accepted: integer }`; needs `alerts` enabled; creates website notifications, idempotent by alert id |
| `POST /sync/heartbeat` | `{ deviceId, toolIds: string[] (0..50) }` | `{ ok: true }` |
| `POST /sync/heartbeat/stop` | `{ deviceId, toolIds: string[] (1..50) }` | `{ ok: true }`; pauses heartbeat monitoring for those sources, keeping their interval, and changes nothing else (never consent, never creates a source). The next `POST /sync/heartbeat` naming a source resumes it |
| `GET /notifications?cursor=` | | `{ items: Notification[], unread: integer, nextCursor: string\|null }` |
| `POST /notifications/read` | `{ ids: string[] (1..100) }` or `{ all: true }` | `{ unread: integer }` |

Sending data for a type that is not enabled, or with a `declarationVersion` other than the consented one, is 403 `consent_required` and stores nothing. The app then stops sending that tool's data and asks again. Consent turned off or deleted on the website is final: the app never re-enables it by itself.

A tool with `heartbeatSec` set and something enabled, silent for more than 3 intervals (minimum 5 minutes), raises one "stopped reporting" notification; it re-arms when the device reports again. Signing out on purpose does not count as an alarm if the app first calls `POST /sync/heartbeat/stop`. `PUT /sync/{toolId}` is never used for this, only for an explicit consent action.

`Notification` = `{ id, createdAt, category: "ticket"|"billing"|"renewal"|"tool"|"account", severity: "info"|"warning"|"critical", title, body, path: string|null (site-relative), readAt: string|null }`

## Server behaviour the app relies on

- Synced records are kept for `retentionDays` (90), reported by `GET /sync`.
- Everything is scoped to the signed-in member, with limits on sources, request rate and records per day.
- The website lets members see each synced source, turn data types off and delete data. It cannot turn a type on: consent for new data is given in the app.

## App side

Tools save only through the app's storage (SQLite, one namespace per tool). A tool declares its data types and `declarationVersion`; everything is local until the member accepts a prompt that names the tool, lists each data type with its description, states the retention period and that TekWorks will store the data. Types are individually selectable and none is preselected. Local alerts and OS notifications work with sync off and signed out.
