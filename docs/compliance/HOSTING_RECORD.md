# Hosting record for Skjald Cloud (draft)

Status: **DRAFT.** The code names no region. Everything below that is not in the repository is **OPEN** until a person with access to the host fills it in. Do not publish a region on the site or in the app until this table is complete and checked on the host.

| Item | Entry | Source |
|---|---|---|
| Service (API, worker, ffmpeg, diarization) | Docker Compose stack `skjald-api`, deployed through Coolify on a shared host | `cloud/docker-compose.prod.yml` |
| Database | Postgres 16 in the same stack, volume `pgdata`, not published to any port | same file |
| Temporary audio | Volume `audio` mounted at `/data` on the same host | same file |
| Host provider | **OPEN** (the task for Magnus names Hetzner Nuremberg as the current host, unconfirmed here) | Magnus task, 13 Dec |
| Host region and country | **OPEN** (Nuremberg would be Germany, EU) | needs host console |
| Backups: where, how long, encrypted | **OPEN** | needs host console |
| Disk and database encryption at rest | **OPEN** | needs host console |
| Log retention | journald with MaxRetentionSec=30day set at first deploy; Loki retention **OPEN** | `docker-compose.prod.yml`, DEPLOY.md |
| Who has admin access | **OPEN** | needs host console |
| Hosting DPA | **OPEN** | see `DPA_CHECKLIST.md` |
| Client IP handling | Stored only as a salted hash (production refuses the default salt, PR 424); proxy sets the forwarded header | `.env.example`, `cloud/src/config.ts` |

## What a person must check on the host

Run these on the host or read them in its console, then replace the OPEN cells and commit: provider and datacentre location, backup destination and schedule, whether the volumes are encrypted, who holds SSH or console access, and the log retention in force.

## What the app and site may claim from this

Nothing about location until the table above is complete. Even then, EU hosting of the service does not make processing EU only: the speech and write-up providers have their own regions (see `ROPA.md`).
