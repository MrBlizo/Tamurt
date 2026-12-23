#!/bin/sh
# A real CalDAV and CardDAV server for the tests: ./start.sh /tmp/tamurt-radicale 15232
# Needs Radicale (pip install radicale). User "sara", password "test-only".
set -e
DIR="$1"; PORT="${2:-15232}"
rm -rf "$DIR"; mkdir -p "$DIR/data"
printf 'sara:test-only\n' > "$DIR/users"
cat > "$DIR/config" <<EOF
[server]
hosts = 127.0.0.1:$PORT
[auth]
type = htpasswd
htpasswd_filename = $DIR/users
htpasswd_encryption = plain
[storage]
filesystem_folder = $DIR/data
EOF
python3 -m radicale --config "$DIR/config" > "$DIR/log" 2>&1 &
echo $! > "$DIR/pid"
for i in $(seq 1 40); do curl -s -o /dev/null "http://127.0.0.1:$PORT/" && break; sleep 0.25; done
U="http://127.0.0.1:$PORT/sara"
mk() { curl -sf -u sara:test-only -X MKCOL "$U/$1/" -H 'Content-Type: application/xml' --data "<?xml version=\"1.0\"?><mkcol xmlns=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\" xmlns:A=\"urn:ietf:params:xml:ns:carddav\" xmlns:I=\"http://apple.com/ns/ical/\"><set><prop><resourcetype><collection/>$2</resourcetype><displayname>$3</displayname>$4</prop></set></mkcol>"; }
mk work '<C:calendar/>' 'Work' '<C:supported-calendar-component-set><C:comp name="VEVENT"/><C:comp name="VTODO"/></C:supported-calendar-component-set><I:calendar-color>#2f6fd6ff</I:calendar-color>'
mk people '<A:addressbook/>' 'People' ''
echo "CalDAV test server on port $PORT"
