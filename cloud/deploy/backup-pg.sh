#!/bin/sh
# Nightly Postgres dump for the Skjald Cloud stack, run on the Coolify host (cron, as a user that may use docker).
#   0 3 * * *  /opt/skjald/backup-pg.sh >> /var/log/skjald-backup.log 2>&1
# Keeps KEEP days (default 14) in BACKUP_DIR (default /var/backups/skjald). Copy the directory OFF this host
# (rclone, rsync, restic): a backup on the same disk is not a backup. Restore: cloud/docs/DEPLOY.md.
#
# NOT TESTED against a real Coolify host (no Docker daemon was available when this was written).
set -eu
BACKUP_DIR="${BACKUP_DIR:-/var/backups/skjald}"
KEEP="${KEEP:-14}"
# Coolify names containers <service>-<uuid>-<deployId>; find ours by its compose label.
CID="$(docker ps --filter label=com.docker.compose.service=skjald-db --format '{{.ID}}' | head -n 1)"
[ -n "$CID" ] || { echo "no running skjald-db container" >&2; exit 1; }
mkdir -p "$BACKUP_DIR"
OUT="$BACKUP_DIR/skjald-$(date -u +%Y%m%dT%H%M%SZ).dump"
# -Fc: custom format, restorable with pg_restore (selective, parallel, version-tolerant). The credentials
# are the container's own, so nothing secret is on this command line.
docker exec "$CID" sh -c 'pg_dump -U "$POSTGRES_USER" -d "$POSTGRES_DB" -Fc --exclude-table-data=jobs' > "$OUT.partial"
mv "$OUT.partial" "$OUT"
# A dump that is suspiciously small is a failed dump.
[ "$(wc -c < "$OUT")" -gt 2000 ] || { echo "dump is under 2 kB, treating as failed: $OUT" >&2; exit 1; }
find "$BACKUP_DIR" -name 'skjald-*.dump' -mtime +"$KEEP" -delete
echo "ok $OUT"
