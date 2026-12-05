#!/bin/sh
set -eu

mkdir -p "${GNUPGHOME}" "${PASSWORD_STORE_DIR}"
chmod 700 "${GNUPGHOME}"

# Initialize a local passwordless GPG key + pass store once inside /data
# so headless proton-bridge has a persistent keychain across container restarts.
if [ ! -f "${PASSWORD_STORE_DIR}/.gpg-id" ]; then
    gpg --batch --generate-key <<'EOF'
%no-protection
Key-Type: RSA
Key-Length: 2048
Name-Real: Caviar Proton Bridge
Name-Email: bridge@caviar.local
Expire-Date: 0
%commit
EOF
    pass init "bridge@caviar.local"
fi

exec /app/caviar-proton-sidecar
