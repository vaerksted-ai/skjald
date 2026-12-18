#!/bin/sh
# Nightly Postgres dump for the Skjald Cloud stack, run on the Coolify host (cron, as a user that may use docker).
#   0 3 * * *  RCLONE_REMOTE=skjald-r2:skjald-backups /opt/skjald/backup-pg.sh >> /var/log/skjald-backup.log 2>&1
# Keeps KEEP days (default 14) in BACKUP_DIR (default /var/backups/skjald). Each dump is encrypted with age to the
# public key in AGE_RECIPIENT_FILE (default /etc/skjald/backup-age.pub), then copied to RCLONE_REMOTE by rclone.
# Off-host copies older than OFFHOST_KEEP days (default 14) are deleted. Restore: cloud/docs/DEPLOY.md.
#
# The dump leaves out the rows that hold meeting content: jobs (--exclude-table-data=jobs, so no transcript, outcome
# or request) and the sync tables (--exclude-table-data=sync_objects for the ciphertext, --exclude-table-data=sync_state
# for the wrapped data keys). Data about people (installs, entitlements, usage) stays, so no plain dump survives
# this script: it is removed as soon as the encrypted file is written and it is never the thing that is kept.
#
# Needs on the host: age, rclone, /etc/skjald/backup-age.pub, and an rclone remote that points at EU storage.
set -eu
BACKUP_DIR="${BACKUP_DIR:-/var/backups/skjald}"
KEEP="${KEEP:-14}"
OFFHOST_KEEP="${OFFHOST_KEEP:-14}"
AGE_RECIPIENT_FILE="${AGE_RECIPIENT_FILE:-/etc/skjald/backup-age.pub}"
RCLONE_REMOTE="${RCLONE_REMOTE:-}"
RCLONE_CONFIG="${RCLONE_CONFIG:-/etc/skjald/rclone.conf}"

# Encrypting is not optional: without age there is no safe dump to write.
command -v age >/dev/null 2>&1 || { echo "age is not installed; refusing to write an unencrypted dump" >&2; exit 1; }
[ -r "$AGE_RECIPIENT_FILE" ] || { echo "no age public key at $AGE_RECIPIENT_FILE" >&2; exit 1; }
RECIPIENT="$(tr -d ' \t\r\n' < "$AGE_RECIPIENT_FILE")"
[ -n "$RECIPIENT" ] || { echo "the age public key file $AGE_RECIPIENT_FILE is empty" >&2; exit 1; }
# A copy on this host's own disk is not a backup, so a run without an off-host target fails loudly.
[ -n "$RCLONE_REMOTE" ] || { echo "RCLONE_REMOTE is not set; the dump would stay on this host only" >&2; exit 1; }
command -v rclone >/dev/null 2>&1 || { echo "rclone is not installed" >&2; exit 1; }

# Coolify names containers <service>-<uuid>-<deployId>. The host also runs a preview stack with its own skjald-db,
# so pick the database by the Coolify app name as well as the service label, and never guess between two matches.
APP_NAME="${SKJALD_APP_NAME:-skjald-cloud-staging}"
CID="$(docker ps --filter label=com.docker.compose.service=skjald-db --format '{{.ID}}|{{.Label "coolify.resourceName"}}' | awk -F'|' -v want="$APP_NAME" '$2 == want { print $1 }')"
[ -n "$CID" ] || { echo "no running skjald-db container for $APP_NAME (set SKJALD_APP_NAME)" >&2; exit 1; }
[ "$(printf '%s\n' "$CID" | wc -l)" -eq 1 ] || { echo "more than one skjald-db container for $APP_NAME; refusing to pick one" >&2; exit 1; }
mkdir -p "$BACKUP_DIR"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
PLAIN="$BACKUP_DIR/skjald-$STAMP.dump.partial"
OUT="$BACKUP_DIR/skjald-$STAMP.dump.age"
# The plain dump must not survive a failed encryption either.
trap 'rm -f "$PLAIN"' EXIT
# -Fc: custom format, restorable with pg_restore (selective, parallel, version-tolerant). The credentials
# are the container's own, so nothing secret is on this command line.
docker exec "$CID" sh -c 'pg_dump -U "$POSTGRES_USER" -d "$POSTGRES_DB" -Fc --exclude-table-data=jobs --exclude-table-data=sync_objects --exclude-table-data=sync_state' > "$PLAIN"
# A dump that is suspiciously small is a failed dump.
[ "$(wc -c < "$PLAIN")" -gt 2000 ] || { echo "dump is under 2 kB, treating as failed: $PLAIN" >&2; exit 1; }
age -r "$RECIPIENT" -o "$OUT.partial" "$PLAIN"
mv "$OUT.partial" "$OUT"
rm -f "$PLAIN"
echo "encrypted $OUT ($(wc -c < "$OUT") bytes)"

rclone --config "$RCLONE_CONFIG" copyto "$OUT" "$RCLONE_REMOTE/$(basename "$OUT")"
rclone --config "$RCLONE_CONFIG" delete "$RCLONE_REMOTE" --min-age "${OFFHOST_KEEP}d" --include 'skjald-*.dump.age'
echo "copied to $RCLONE_REMOTE"

# The local copies are encrypted, so a longer local keep costs nothing in privacy. 14 days lets one bad night go
# unnoticed over a weekend; the off-host copy is the one that matters.
find "$BACKUP_DIR" -name 'skjald-*.dump.age' -mtime +"$KEEP" -delete
echo "ok $OUT"
