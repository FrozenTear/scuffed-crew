#!/usr/bin/env bash
# Initialize the restic backup repository.
# Run once before the first backup.
#
# Reads /etc/scuffed-crew/backup.env when the variables below are not already
# set. SFTP_COMMAND, when set, is passed to `restic init` as one
# -o sftp.command= argument. Leave it unset for s3, b2, and rest.
#
# Environment (required):
#   RESTIC_REPOSITORY       Off-host restic repo (local paths need BACKUP_ALLOW_LOCAL_REPO=1)
#   RESTIC_PASSWORD         or RESTIC_PASSWORD_FILE (mode 600, outside the repo)
#   SFTP_COMMAND            Optional ssh command for an sftp: repository

set -euo pipefail
# A parent `bash -x` would print the restic password while it is checked.
set +x

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
# shellcheck source=lib/restic-access.sh
source "${SCRIPT_DIR}/lib/restic-access.sh"
apply_backup_env_file
load_restic_access

echo "Initializing restic repository at ${RESTIC_REPOSITORY}..."
restic_invoke init

echo "Repository initialized. You can now run backup.sh."
