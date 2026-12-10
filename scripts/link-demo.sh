#!/usr/bin/env bash
# A local S1 demonstration: two independent awui-serve processes, real mTLS code linking,
# one linked session listing, one fake remote task and its report. Never uses the owner's config.
set -euo pipefail
cd "$(dirname "$0")/.."
BIN="${AWUI_SERVE_BIN:-$HOME/.cache/awui-target-l5/debug/awui-serve}"
if [[ ! -x "$BIN" ]]; then
  echo "link-demo: awui-serve not found at $BIN" >&2
  echo "Build it with: CARGO_TARGET_DIR=\"$CARGO_TARGET_DIR\" cargo build -p awui-serve" >&2
  echo "Set AWUI_SERVE_BIN or run with CARGO_TARGET_DIR=$HOME/.cache/awui-target-l5" >&2
  exit 1
fi
ROOT="$(mktemp -d "${TMPDIR:-/tmp}/awui-link-demo.XXXXXX")"
PIDS=()
cleanup() {
  for pid in "${PIDS[@]:-}"; do
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
  rm -rf "$ROOT"
}
trap cleanup EXIT INT TERM
mkdir -p "$ROOT"/{a/state,a/config,a/home,b/state,b/config,b/home,b/work}
start() {
  local side="$1" name="$2"
  mkdir -p "$ROOT/$side/home"
  cat >"$ROOT/$side/config/config.yml" <<EOF
link:
  enabled: true
  name: $name
  reachable_on: 127.0.0.1:0
  port: 0
EOF
  HOME="$ROOT/$side/home" HOST=127.0.0.1 PORT=0 \
    AWUI_CONFIG_DIR="$ROOT/$side/config" AWUI_STATE_DIR="$ROOT/$side/state" \
    WORKSPACE_ROOTS="$ROOT" AWUI_HARNESSES=fake AWUI_FAKE_DELAY_MS=0 \
    AWUI_HERDR=0 AWUI_TESTING=1 "$BIN" >"$ROOT/$side/server.log" 2>&1 &
  PIDS+=("$!")
  local port
  port="$(python3 - "$ROOT/$side/server.log" <<'PY'
import pathlib,time,sys
log=sys.argv[1]
for _ in range(100):
    for line in pathlib.Path(log).read_text(errors="replace").splitlines():
        if " listening on http://127.0.0.1:" in line:
            print(line.rsplit(":",1)[-1]);sys.exit(0)
    time.sleep(.05)
sys.exit("timed out starting server")
PY
)"
  echo "$port"
}
A_PORT="$(start a A)"
B_PORT="$(start b B)"
export ROOT A_PORT B_PORT
python3 - <<'PY'
import json,os,sys,time,urllib.request,urllib.error
root=os.environ["ROOT"]
def call(port,method,path,body=None):
    data=None if body is None else json.dumps(body).encode()
    request=urllib.request.Request(f"http://127.0.0.1:{port}{path}",data=data,method=method)
    if data:request.add_header("Content-Type","application/json")
    try:
        with urllib.request.urlopen(request,timeout=10) as reply:return json.load(reply)
    except urllib.error.HTTPError as error:
        print(path,error,error.read().decode(),flush=True)
        raise
a,b=int(os.environ["A_PORT"]),int(os.environ["B_PORT"])
code=call(b,"POST","/api/computers/pairing",{"level":"run_agents","folders":[root]})["code"]
linked=call(a,"POST","/api/computers/link",{"code":code})
print(f"Linked A → {linked['name']} ({linked['id']})")
workspace=call(b,"POST","/api/workspaces/open",{"path":root})
chat=call(b,"POST","/api/chats",{"workspaceId":workspace["id"],"harnessId":"fake"})
call(b,"POST",f"/api/chats/{chat['chatId']}/messages",{"text":"A session on B"})
start=time.time()
while time.time()-start<10:
    if call(a,"GET","/api/computers")["computers"][0]["state"]=="online":break
    time.sleep(.1)
else:sys.exit("linked computer did not come online")
rows=call(a,"GET","/api/sessions?computers=1")
print("Linked sessions:")
print(json.dumps([{"id":row["id"],"title":row["title"],"computer":row.get("computer",{})["name"]} for row in rows["sessions"] if row.get("computer")],indent=2))
created=call(a,"POST","/api/workspaces/open",{"path":root})
parent=call(a,"POST","/api/chats",{"workspaceId":created["id"],"harnessId":"fake"})
chat=parent["chatId"]
call(a,"POST",f"/api/chats/{chat}/messages",{"text":"delegate computer:B with tool output"})
start=time.time()
while time.time()-start<15:
    snapshot=call(a,"GET",f"/api/chats/{chat}")
    tasks=snapshot.get("delegated",[])
    if any(task.get("state")=="result_available" and task.get("host")=="B" for task in tasks):break
    time.sleep(.1)
else:sys.exit(f"remote task did not settle: {tasks}")
tasks=[task for task in tasks if task.get("host")=="B"]
print("Remote task report:")

for task in tasks:
    print(f"- task {task['id']} on {task.get('host','B')}: {task['outcome']}")
    print((task.get("result") or {}).get("finalText", "") or (task.get("result") or {}).get("error") or task.get("error") or "(no report)")
    if task["outcome"] not in ("done","cancelled"):sys.exit("remote delegation failed")
PY
