#!/bin/sh
# Replaces the whole database with the content of a backup.
#
#   deploy/restore.sh deploy/backups/tramed-20261203T020000Z.dump
#
# Everything recorded since that backup is lost. The server is stopped
# while the database is replaced, and started again after.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
file=${1:?usage: deploy/restore.sh <backup file>}
test -s "$file" || { echo "restore: $file is missing or empty" >&2; exit 1; }

compose() {
    docker compose -f "$here/compose.yaml" "$@"
}

printf 'This replaces every account and project with %s. Type "restore" to go on: ' "$file"
read -r answer
[ "$answer" = "restore" ] || { echo "restore: nothing was changed" >&2; exit 1; }

compose stop server
# The backup is checked before anything is removed.
compose exec -T postgres pg_restore --list > /dev/null < "$file"
compose exec -T postgres dropdb --username tramed --force tramed
compose exec -T postgres createdb --username tramed tramed
# One transaction: the backup is restored whole or not at all.
compose exec -T postgres \
    pg_restore --username tramed --dbname tramed --single-transaction --exit-on-error < "$file"
compose start server
echo "restore: done"
