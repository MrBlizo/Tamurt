#!/usr/bin/env bash
# Starts a throwaway Dovecot IMAP server for Tamurt's server tests.
# Any user name signs in with the password "secret"; each test uses its own user.
set -euo pipefail
ROOT="${1:-/tmp/tamurt-dovecot}"
PORT="${2:-10143}"
rm -rf "$ROOT" && mkdir -p "$ROOT"/{run,state,mail}
ME="$(id -un)"; GROUP="$(id -gn)"
# login processes may not run as root: use the package's unprivileged users then
LOGIN_USER="$ME"; INTERNAL_USER="$ME"
if [ "$(id -u)" = "0" ]; then
  LOGIN_USER="dovenull"; INTERNAL_USER="dovecot"; ME="dovecot"; GROUP="$(id -gn dovecot)"
  chown -R dovecot "$ROOT/mail"
fi
# a certificate that no authority signed, like the one of Proton Mail Bridge
openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=127.0.0.1" -addext "subjectAltName=IP:127.0.0.1" -keyout "$ROOT/key.pem" -out "$ROOT/cert.pem" 2>/dev/null
# rules (Sieve) for the automatic-reply test, when the package is there: port + 47
PROTOCOLS="imap"; SIEVE=""
if [ -x /usr/lib/dovecot/managesieve-login ]; then
  PROTOCOLS="imap sieve"
  SIEVE="service managesieve-login {
  chroot =
  inet_listener sieve {
    port = $((PORT + 47))
  }
}
plugin {
  sieve = file:~/sieve;active=~/.dovecot.sieve
}"
fi
cat > "$ROOT/dovecot.conf" <<CONF
protocols = $PROTOCOLS
listen = 127.0.0.1, 127.0.0.2
base_dir = $ROOT/run
state_dir = $ROOT/state
log_path = $ROOT/dovecot.log
ssl = yes
ssl_cert = <$ROOT/cert.pem
ssl_key = <$ROOT/key.pem
disable_plaintext_auth = no
auth_mechanisms = plain login
first_valid_uid = 0
default_login_user = $LOGIN_USER
default_internal_user = $INTERNAL_USER
mail_location = maildir:$ROOT/mail/%u
mail_uid = $ME
mail_gid = $GROUP
passdb {
  driver = static
  args = password=secret
}
userdb {
  driver = static
  args = uid=$ME gid=$GROUP home=$ROOT/mail/%u
}
service imap-login {
  chroot =
  inet_listener imap {
    port = $PORT
  }
  inet_listener imaps {
    port = 0
  }
}
$SIEVE
service anvil {
  chroot =
}
namespace inbox {
  inbox = yes
  separator = /
  mailbox Sent {
    special_use = \Sent
    auto = create
  }
  mailbox Drafts {
    special_use = \Drafts
    auto = create
  }
  mailbox Trash {
    special_use = \Trash
    auto = create
  }
  mailbox Junk {
    special_use = \Junk
    auto = create
  }
  mailbox Archive {
    special_use = \Archive
    auto = create
  }
}
protocol imap {
  imap_idle_notify_interval = 1 secs
}
CONF
pkill -f "dovecot -c $ROOT/dovecot.conf" 2>/dev/null || true
dovecot -c "$ROOT/dovecot.conf"
pkill -f "smtp.py $((PORT + 1)) " 2>/dev/null || true
nohup python3 "$(dirname "$0")/smtp.py" "$((PORT + 1))" "$ROOT/cert.pem" "$ROOT/key.pem" "$ROOT/sent" >"$ROOT/smtp.log" 2>&1 &
for i in $(seq 1 30); do
  if (exec 3<>/dev/tcp/127.0.0.1/$PORT) 2>/dev/null; then echo "dovecot ready on 127.0.0.1:$PORT"; exit 0; fi
  sleep 0.3
done
echo "dovecot did not start"; cat "$ROOT/dovecot.log" || true; exit 1
