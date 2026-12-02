#!/bin/sh
# Writes a copy of the whole database to a dated file, and removes the
# copies older than KEEP_DAYS (14 by default).
#
#   deploy/backup.sh [directory]        # default: deploy/backups
#
# The copies stay on this machine. Send them somewhere else too: a backup
# on the machine it protects does not survive losing that machine.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
directory=${1:-"$here/backups"}
keep_days=${KEEP_DAYS:-14}

mkdir -p "$directory"
chmod 700 "$directory"
file="$directory/tramed-$(date -u +%Y%m%dT%H%M%SZ).dump"

# Written under another name first: a copy that stopped half-way never
# looks like a backup.
umask 077
docker compose -f "$here/compose.yaml" exec -T postgres \
    pg_dump --username tramed --dbname tramed --format custom > "$file.part"
test -s "$file.part"
mv "$file.part" "$file"

find "$directory" -name 'tramed-*.dump' -mtime "+$keep_days" -delete
echo "$file"
