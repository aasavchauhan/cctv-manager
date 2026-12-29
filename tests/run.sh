#!/bin/bash
# Tests everything against a pretend camera. Needs Rust, MinGW, Python, openssl and ffmpeg.
# TEST_ARGS goes to the tests, such as TEST_ARGS="--skip microphone".
# usage: tests/run.sh WORK_FOLDER FFMPEG_EXE   (WORK_FOLDER as a Windows path, like C:/temp/cam)
set -e
cd "$(dirname "$0")/.."; W="$1"; export CAMMAN_FFMPEG="$2" SIM_DIR="$W/sim"; mkdir -p "$W/sim" "$W/shots"
[ -f "$W/sim/cert.pem" ] || MSYS_NO_PATHCONV=1 openssl req -x509 -newkey rsa:2048 -nodes -keyout "$W/sim/key.pem" -out "$W/sim/cert.pem" -days 30 -subj "/CN=General" 2>/dev/null
[ -f "$W/sim/cert2.pem" ] || MSYS_NO_PATHCONV=1 openssl req -x509 -newkey rsa:2048 -nodes -keyout "$W/sim/key2.pem" -out "$W/sim/cert2.pem" -days 30 -subj "/CN=General" 2>/dev/null
[ -f "$W/sim/cam.h264" ] || "$2" -hide_banner -loglevel error -f lavfi -i "testsrc2=size=1280x720:rate=15:duration=8" -c:v libx264 -profile:v main -g 15 -bf 0 -slices 1 -x264-params "scenecut=0:repeat-headers=1" -b:v 1500k -f h264 "$W/sim/cam.h264"
[ -f "$W/sim/cam.h265" ] || "$2" -hide_banner -loglevel error -f lavfi -i "testsrc2=size=1280x720:rate=15:duration=8" -c:v libx265 -g 15 -bf 0 -x265-params "scenecut=0:repeat-headers=1:slices=1:open-gop=0:log-level=none" -b:v 1500k -f hevc "$W/sim/cam.h265"
T="${CARGO_TARGET_DIR:-target}/debug"
cargo test --workspace --no-run 2>&1 | grep -E '^(error|warning)' -A7 || true
cargo build -p cctv-manager --features selftest 2>&1 | grep -E '^error' -A7 || true
cp "$T/cctv-manager.exe" "$W/selftest.exe"
sim() { exec python tests/sim/fake_camera.py "$W/sim/cert.pem" "$W/sim/key.pem" "$W/sim/cam.h264" --http 443 --rtsp 554 "$@"; }
sim --host 127.0.0.2 > "$W/sim2.log" 2>&1 & A=$!
sim --host 127.0.0.3 --plain --strict --people --model CP-UNR-104F1 --channels 4 > "$W/sim3.log" 2>&1 & B=$!
trap 'kill $A $B 2>/dev/null' EXIT
rm -rf "$W/data" "$W/shots" "$W/saved"; mkdir -p "$W/data" "$W/shots"
echo '{"devices":[{"ip":"127.0.0.2","model":"CP-UNC-TA21L3B-LQ","brand":"CPPLUS","name":"Front gate"},{"ip":"127.0.0.3","model":"CP-UNR-104F1","brand":"CPPLUS"}],"folder":"'"$W"'/saved"}' > "$W/data/settings.json"
sleep 2; for x in $A $B; do kill -0 $x 2>/dev/null || { echo "A pretend camera did not start. Is another one still running?"; cat "$W/sim2.log" "$W/sim3.log"; exit 1; }; done
(CAMMAN_DATA="$W/data" CAMMAN_SHOTS="$W/shots" timeout 150 "$W/selftest.exe" > "$W/gui.txt" 2>&1; echo "window exit code $?" >> "$W/gui.txt") & G=$!
BAD=0
CAMMAN_DATA="$W/data-unit" cargo test --workspace -- --include-ignored $TEST_ARGS > "$W/tests.txt" 2>&1 || BAD=1
wait $G || true
grep -E '^(test |error)|panicked|never saw|left:|right:|assertion' "$W/tests.txt" || true
echo "--- window"; cat "$W/gui.txt"; echo "--- app log"; cat "$W/data/log.txt"; echo "--- saved"; ls -la "$W/saved"
grep -q "window exit code 0" "$W/gui.txt" || BAD=1
echo "--- brightness changes the camera received"; grep -ao "Brightness>[0-9]*<" "$W/sim2.log" | grep . || { echo "none, but there should be some"; BAD=1; }
echo "--- refused logins and errors seen by the cameras"; if cat "$W/sim2.log" "$W/sim3.log" | grep -avE '"(ready|play|set|stale|find_close|find_destroy|add_user)"'; then BAD=1; else echo none; fi
[ $BAD = 0 ] && echo "ALL GOOD" || echo "SOMETHING FAILED, see above"
exit $BAD
