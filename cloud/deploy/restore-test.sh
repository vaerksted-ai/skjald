#!/bin/sh
# Prove a backup is readable and complete: restore a dump into a scratch database in the skjald-db container,
# compare the tables that matter with the live database and confirm the jobs and sync tables came back empty
# (no meeting content or keys), then drop the scratch database. A quiet database passes. Runs the newest dump
# unless a file is given.
#   /opt/skjald/restore-test.sh                        # newest dump from BACKUP_DIR
#   /opt/skjald/restore-test.sh /path/to/skjald-x.dump.age
# Needs: the age private key (AGE_KEY_FILE, default /etc/skjald/backup-age.key). Keep that key off the Cloud host
# in normal life; this script is the one place it belongs for a few minutes. Read it in, do not copy it there.
set -eu
BACKUP_DIR="${BACKUP_DIR:-/var/backups/skjald}"
AGE_KEY_FILE="${AGE_KEY_FILE:-/etc/skjald/backup-age.key}"
SCRATCH="skjald_restore_test"
FILE="${1:-$(ls -1t "$BACKUP_DIR"/skjald-*.dump.age 2>/dev/null | head -n 1)}"
[ -n "${FILE:-}" ] || { echo "no dump found in $BACKUP_DIR" >&2; exit 1; }
[ -r "$FILE" ] || { echo "cannot read $FILE" >&2; exit 1; }
[ -r "$AGE_KEY_FILE" ] || { echo "no age private key at $AGE_KEY_FILE" >&2; exit 1; }
command -v age >/dev/null 2>&1 || { echo "age is not installed" >&2; exit 1; }
# Coolify names containers <service>-<uuid>-<deployId>. The host also runs a preview stack with its own skjald-db,
# so pick the database by the Coolify app name as well as the service label, and never guess between two matches.
APP_NAME="${SKJALD_APP_NAME:-skjald-cloud-staging}"
CID="$(docker ps --filter label=com.docker.compose.service=skjald-db --format '{{.ID}}|{{.Label "coolify.resourceName"}}' | awk -F'|' -v want="$APP_NAME" '$2 == want { print $1 }')"
[ -n "$CID" ] || { echo "no running skjald-db container for $APP_NAME (set SKJALD_APP_NAME)" >&2; exit 1; }
[ "$(printf '%s\n' "$CID" | wc -l)" -eq 1 ] || { echo "more than one skjald-db container for $APP_NAME; refusing to pick one" >&2; exit 1; }

psql_scratch() { docker exec -i "$CID" sh -c "psql -U \"\$POSTGRES_USER\" -d $SCRATCH -tAc '$1'"; }
psql_live() { docker exec -i "$CID" sh -c "psql -U \"\$POSTGRES_USER\" -d \"\$POSTGRES_DB\" -tAc '$1'"; }
drop_scratch() { docker exec -i "$CID" sh -c "dropdb -U \"\$POSTGRES_USER\" --if-exists $SCRATCH" >/dev/null 2>&1 || true; }
trap drop_scratch EXIT

echo "restoring $FILE into $SCRATCH"
drop_scratch
docker exec -i "$CID" sh -c "createdb -U \"\$POSTGRES_USER\" $SCRATCH"
age -d -i "$AGE_KEY_FILE" "$FILE" | docker exec -i "$CID" sh -c "pg_restore -U \"\$POSTGRES_USER\" -d $SCRATCH --no-owner"

FAIL=0
for t in installs entitlements usage daily_cost; do
  if ! got="$(psql_scratch "SELECT count(*) FROM $t")"; then
    echo "STOP: cannot count $t in the restored copy" >&2; FAIL=1; continue
  fi
  if ! live="$(psql_live "SELECT count(*) FROM $t")"; then
    echo "STOP: cannot count $t in the live database" >&2; FAIL=1; continue
  fi
  echo "$t: $got restored, $live live"
  if [ "$got" -eq 0 ] && [ "$live" -gt 0 ]; then
    echo "STOP: $t has $live rows live but none in the dump" >&2; FAIL=1
  fi
done
jobs_rows="$(psql_scratch 'SELECT count(*) FROM jobs')"
echo "jobs: $jobs_rows rows (must be 0)"
[ "$jobs_rows" -eq 0 ] || { echo "STOP: the dump contains job rows, it was written before the exclusion" >&2; FAIL=1; }
# The sync tables hold synced meeting content and its keys; a dump must carry their schema and no rows.
# A dump taken before the sync tables existed has no such table, which is not a failure.
for t in sync_objects sync_state; do
  n="$(psql_scratch "SELECT count(*) FROM $t" 2>/dev/null || echo absent)"
  case "$n" in
    absent) echo "$t: no such table in this dump (written before the sync tables existed)" ;;
    0) echo "$t: 0 rows (must be 0)" ;;
    *) echo "STOP: the dump contains $t rows, it was written before the exclusion" >&2; FAIL=1 ;;
  esac
done
[ "$FAIL" -eq 0 ] || exit 1
echo "ok: $FILE restores and matches the rows that must survive"
