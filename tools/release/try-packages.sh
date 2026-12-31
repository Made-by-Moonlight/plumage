#!/usr/bin/env bash
set -euo pipefail

usage='usage: try-packages.sh FOLDER_WITH_THE_RELEASE_FILES CLONE_OF_THE_TAP'
dist=$(cd "${1:?$usage}" && pwd)
generator=$(cd "${2:?$usage}" && pwd)/scripts/write-plumage.py
tap=plumage-try/tap
data=$HOME/.local/share/plumage
export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_UPGRADE=1 HOMEBREW_NO_INSTALL_CLEANUP=1
export HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK=1 HOMEBREW_NO_ENV_HINTS=1
unset XDG_DATA_HOME PLUMAGE_HOME PLUMAGE_SERVER

taps=$(brew --repository)/Library/Taps
board=$(brew --prefix)/var/plumage-server
logs=$(brew --prefix)/var/log
if [[ -n ${XDG_CONFIG_HOME:-} ]]; then settings=$XDG_CONFIG_HOME/homebrew/services; else settings=$HOME/.homebrew/services; fi
for there in "$data" "$settings/plumage.env" "$board" "$taps/${tap%/*}" "$(brew --prefix)"/opt/plumage*; do
  if [[ -e $there ]]; then
    echo "try-packages.sh: $there exists, and this would change or remove it" >&2
    exit 1
  fi
done

step() { printf '\n== %s\n' "$*"; }

service_said() {
  local service log
  for service in "$@"; do
    case $service in
      plumage) log="plumage-roost" ;;
      *) log=$service ;;
    esac
    printf '\n== What %s said\n' "$service" >&2
    brew services info "$tap/$service" >&2 || true
    if [[ $(uname) == Darwin ]]; then
      launchctl print "gui/$(id -u)/homebrew.mxcl.$service" >&2 || true
    else
      systemctl --user status --no-pager "*.$service.service" >&2 || true
      journalctl --user --no-pager --lines 60 --unit "*.$service.service" >&2 || true
    fi
    tail -n 60 "$logs/$log.log" >&2 || true
  done
}

both_answer() {
  until_it_works "$plumage" board || { service_said plumage-server; return 1; }
  until_it_works "$plumage" plumes || { service_said plumage-server plumage; return 1; }
}

clean_up() {
  local failed=$?
  set +e
  step "Clean up"
  needed=$(brew deps --union --installed "$tap/plumage-claude" "$tap/plumage-codex")
  [[ $failed == 0 ]] || service_said plumage-server plumage plumage-tray
  brew services stop "$tap/plumage"
  brew services stop "$tap/plumage-server"
  if [[ $(uname) == Darwin ]]; then
    pkill -x Plumage
    brew uninstall --cask --zap --force "$tap/plumage-app"
  else
    [[ -z ${screen:-} ]] || kill "$screen"
    brew services stop "$tap/plumage-tray"
    brew uninstall --force "$tap/plumage-tray" "$tap/plumage-desktop"
  fi
  brew uninstall --force "$tap/plumage-server" "$tap/plumage" "$tap/plumage-claude" "$tap/plumage-codex"
  comm -13 <(sort <<< "$installed_before") <(sort -u <<< "$needed") | xargs -I{} brew uninstall --force --ignore-dependencies {}
  brew untrust "$tap"
  rm -rf "${release%/*}"
  rm -rf "${taps:?}/${tap%/*}" "$board" "$data" "$settings/plumage.env" "$logs"/plumage-{server,roost,tray}.log
  exit "$failed"
}

until_it_works() {
  local seen
  for _ in $(seq 300); do
    if seen=$("$@" 2>&1); then return; fi
    sleep 0.2
  done
  printf 'try-packages.sh: gave up after 60 s waiting for: %s\nIt last saw:\n%s\n' "$*" "$seen" >&2
  return 1
}

until_it_says() {
  local pattern=$1 now seen=
  for _ in $(seq 750); do
    now=$("$plumage" plumes 2>&1 | tr -s ' ') || true
    seen+=$now$'\n'
    if grep -q -- "$pattern" <<< "$seen"; then return; fi
    sleep 0.2
  done
  printf 'try-packages.sh: gave up after 150 s waiting for `plumage plumes` to say: %s\nIt said, over the whole wait:\n%s\n' \
    "$pattern" "$(sort -u <<< "$seen")" >&2
  return 1
}

confined() {
  if grep "cannot be confined" "$logs/plumage-roost.log" >&2; then
    echo "The roost outside brew test runs no agent, as it says above, so no packaged harness started in its sandbox" >&2
    exit 1
  fi
}
says() { "$plumage" plumes | tr -s ' ' | grep "$@"; }
last_found() { grep 'found these harnesses\|no harness is installed' "$logs/plumage-roost.log" | tail -n 1 | grep "$@"; }
sums() { find "$(brew --prefix)/opt/plumage-$1/libexec/" -type f -exec shasum -a 256 {} + | LC_ALL=C sort; }

installed_before=$(brew list --formula -1)
trap clean_up EXIT
version=$(basename "$dist"/plumage-[0-9]*-x86_64-unknown-linux-gnu.tar.gz | cut -d- -f2)
tapped=$taps/${tap/\//\/homebrew-}
release=$(mktemp -d)/v$version
mkdir -p "$tapped/scripts" "$release"
find "$dist" -maxdepth 1 \( -name '*.tar.gz' -o -name '*.zip' \) -exec cp {} "$release/" \;
cp "$generator" "$tapped/scripts/"
(cd "$release" && shasum -a 256 -- *) > "$tapped/SHA256SUMS"
python3 "$tapped/scripts/write-plumage.py" "$version" "$tapped/SHA256SUMS" --url "file://${release%/*}/v#{version}" --tap "$tap"

brew trust "$tap"

step "Style and audit"
brew style "$tap"
brew audit --strict --formula "$tap/plumage" "$tap/plumage-server" "$tap/plumage-claude" "$tap/plumage-codex"
if [[ $(uname) == Darwin ]]; then
  brew audit --strict --cask "$tap/plumage-app"
else
  brew audit --strict --formula "$tap/plumage-tray" "$tap/plumage-desktop"
fi

step "Install and test"
together=("$tap/plumage" "$tap/plumage-server")
[[ $(uname) == Darwin ]] || together+=("$tap/plumage-tray")
brew install --include-test "${together[@]}"
brew test "${together[@]}"
brew deps --formula "$tap/plumage" | grep -qx git-lfs || { echo "plumage does not name git-lfs as a dependency" >&2; exit 1; }
git lfs version
if [[ $(uname) == Linux ]]; then
  brew deps --formula "$tap/plumage" | grep -qx bubblewrap || {
    echo "plumage does not name bubblewrap as a dependency, and its roost does not start without it" >&2
    exit 1
  }
  "$(brew --prefix)/opt/bubblewrap/bin/bwrap" --ro-bind / / --unshare-pid --die-with-parent -- /usr/bin/env true
fi
started=$(brew services list --json | jq -r '.[] | select((.name | startswith("plumage")) and .status != "none") | .name')
[[ -z $started ]] || { echo "Installing started a service: $started" >&2; exit 1; }

step "Run both services with no harness"
logins=${release%/*}/logins
mkdir -p "$settings" "$logins"/{claude,codex}
surroundings() {
  printf 'CLAUDE_CONFIG_DIR=%s\nCODEX_HOME=%s\n' "$logins/claude" "$logins/codex" > "$settings/plumage.env"
  chmod 600 "$settings/plumage.env"
}
surroundings
plumage=$(brew --prefix)/bin/plumage
brew services run "$tap/plumage-server"
brew services run "$tap/plumage"
both_answer
says "no harness is installed"
says "brew install made-by-moonlight/tap/plumage-claude"
until_it_works last_found "no harness is installed"
if refusal=$("$plumage" spawn tawny --harness claude --repo another --remote /nowhere 2>&1); then
  echo "A plume was added although its harness is not installed" >&2
  exit 1
fi
grep "brew install made-by-moonlight/tap/plumage-claude" <<< "$refusal"
says "no plumes here yet"
step "Give the roost a git identity, as a machine with none needs"
"$plumage" identity --name try --email try@example.invalid
"$plumage" identity | grep "this roost's identity: try <try@example.invalid>"
"$plumage" add try-it --title "Try it" --outcome "It was tried" --repo one
if [[ $(uname) == Linux ]] && systemctl --user is-enabled sh.brew.plumage sh.brew.plumage-server; then
  echo "\`brew services run\` made a service start at every login" >&2
  exit 1
fi

repo=${release%/*}/repo
git init --quiet "$repo"
git -C "$repo" -c user.name=try -c user.email=try@example.invalid commit --quiet --allow-empty -m "Start"

try_harness() {
  local harness=$1 plume=$2
  time brew install "$tap/plumage-$harness"
  brew test "$tap/plumage-$harness"
  du -shL "$(brew --prefix)/opt/plumage-$harness/libexec/node_modules"
  if [[ $(uname) == Darwin ]]; then
    find "$(brew --prefix)/opt/plumage-$harness/libexec/" -type f -perm -100 -print0 |
      while IFS= read -r -d '' program; do
        if [[ $(file "$program") == *Mach-O* ]]; then codesign --verify --strict --verbose "$program"; fi
      done
  fi
  sums "$harness" > "${release%/*}/$harness.sums"
  until_it_works last_found "$harness"
  "$plumage" add "for-$harness" --title "Try $harness" --outcome "It was tried" --repo "for-$harness"
  "$plumage" spawn "$plume" --harness "$harness" --repo "for-$harness" --remote "$repo"
  until_it_says "^$plume .*$harness is not logged in.*/opt/plumage-$harness/libexec/login"
  confined
}

step "Add one harness while the roost runs, and see its own program start in the sandbox and ask for a login"
try_harness codex coot
last_found "harnesses: codex$"
step "Add the other"
try_harness claude tawny
last_found "harnesses: claude, codex$"
until_it_says "^coot .*\(claude\|codex\) is not logged in"

if [[ $(uname) != Darwin ]]; then
  step "Run the top bar entry, which finds the roost and the server"
  brew services run "$tap/plumage-tray"
  until_it_works grep "the roost answers" "$logs/plumage-tray.log"
  until_it_works grep "the board's server answers" "$logs/plumage-tray.log"
  until_it_works grep "waits for one\|shown in the desktop's bar\|no session bus" "$logs/plumage-tray.log"
fi

step "Restart both services with other harnesses and a broken Node on the PATH"
for service in plumage plumage-server; do brew services stop "$tap/$service"; done
harnesses=${release%/*}/harnesses
mkdir -p "$harnesses"
install -m 755 /dev/null "$harnesses/agy"
printf '#!/bin/sh\nexit 1\n' > "$harnesses/node"
chmod 755 "$harnesses/node"
printf 'PATH=%s\n' "$harnesses:$PATH" >> "$settings/plumage.env"
for service in plumage-server plumage; do brew services run "$tap/$service"; done
both_answer
"$plumage" show try-it | grep "It was tried"
test -s "$board/plumage.db"
until_it_works last_found "harnesses: claude, codex, antigravity$"
until_it_says "^coot .*claude is not logged in"
until_it_says "^tawny .*claude is not logged in"
if [[ -n ${CI:-} ]]; then
  surroundings
  brew services stop "$tap/plumage"
  brew services run "$tap/plumage"
  brew install opencode
  until_it_works last_found "harnesses: claude, codex, opencode$"
fi

step "Remove one harness while the roost runs"
for harness in claude codex; do
  sums "$harness" | diff "${release%/*}/$harness.sums" - || {
    echo "$harness changed its own files" >&2
    exit 1
  }
done
brew uninstall "$tap/plumage-codex"
until_it_works last_found -v codex
"$plumage" retry coot
until_it_says "^coot .*claude is not logged in"
"$plumage" remove coot
cat "$logs"/plumage-{server,roost}.log

step "Remove the plume, and use its name again"
"$plumage" remove tawny
if says -w tawny; then echo "tawny is still listed after removing it" >&2; exit 1; fi
left=$(find "$data" -name '*tawny*')
[[ -z $left ]] || { printf 'Removing tawny left these:\n%s\n' "$left" >&2; exit 1; }
"$plumage" spawn tawny --harness claude --repo another --remote /nowhere
"$plumage" plumes | grep tawny
"$plumage" remove tawny

if [[ $(uname) == Darwin ]]; then
  step "Install the app and see it reach the server"
  brew install --cask "$tap/plumage-app"
  app=/Applications/Plumage.app
  codesign --verify --deep --strict "$app"
  xattr -dr com.apple.quarantine "$app"
  open "$app"
  until_it_works pgrep -x Plumage
  reaches_the_server() { lsof -nP -a -p "$(pgrep -x Plumage)" -iTCP:7457 -sTCP:ESTABLISHED; }
  for _ in $(seq 6); do
    if until_it_works reaches_the_server; then break; fi
  done
  if ! reaches_the_server; then
    echo "The app does not reach the server. Its connections, and what macOS says of it:" >&2
    lsof -nP -a -p "$(pgrep -x Plumage)" -i >&2 || true
    log show --last 3m --style compact --predicate 'process == "Plumage" OR eventMessage CONTAINS "Plumage("' | tail -n 60 >&2
    exit 1
  fi
  kill "$(pgrep -x Plumage)"
else
  step "Install the app and see its launcher entry open it and reach the server"
  brew install --include-test "$tap/plumage-desktop"
  brew test "$tap/plumage-desktop"
  entry=$(brew --prefix)/opt/plumage-desktop/share/applications/com.madebymoonlight.plumage.desktop
  test -f "$(sed -n 's/^Icon=//p' "$entry")"
  read -ra opens < <(sed -n 's/^Exec=//p' "$entry")
  env -i HOME="$HOME" PATH=/usr/bin:/bin GDK_BACKEND=x11 xvfb-run --auto-servernum "${opens[@]}" &
  screen=$!
  reaches_the_server() { ss -Htnp state established dport = :7457 | grep plumage-desktop; }
  until_it_works reaches_the_server
  pkill -f '^[^ ]*/libexec/plumage-desktop( |$)'
  wait "$screen" || true
  screen=
fi

if [[ $(uname) != Darwin ]]; then
  step "Quit from the top bar, and start again from the launcher"
  label=$(basename "$(brew --prefix)"/opt/plumage/*.service .service)
  units=("$label.service" "$label-server.service" "$label-tray.service")
  at_login() { systemctl --user show --property=Id,UnitFileState "${units[@]}"; }
  all_run() {
    [[ $(systemctl --user is-active "${units[@]}" | grep -cx active) == "${#units[@]}" ]] || return 1
    "$plumage" board && "$plumage" plumes
  }
  click_quit() {
    local icon
    icon=$(busctl --user --no-legend list | awk '$3 == "plumage-tray" { print $1; exit }')
    busctl --user call -- "$icon" /MenuBar com.canonical.dbusmenu Event isvu 4 clicked i 0 0
  }
  nothing_runs() { ! pgrep -f 'plumage-(roost|relay|server|tray|desktop|claude|codex)( |$)'; }
  launchers=$(brew --prefix)/share/applications
  test -f "$launchers/com.madebymoonlight.plumage.desktop"
  starter=$launchers/com.madebymoonlight.plumage.start.desktop
  test -f "$(sed -n 's/^Icon=//p' "$starter")"
  read -ra starts < <(sed -n 's/^Exec=//p' "$starter")
  launch() { env -i HOME="$HOME" PATH=/usr/bin:/bin XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" "${starts[@]}"; }

  systemctl --user enable "$label-server.service"
  before=$(at_login)
  "$plumage" pause
  until_it_works click_quit
  until_it_works nothing_runs
  sleep 10
  nothing_runs
  launch & one=$!
  launch & other=$!
  wait "$one"
  wait "$other"
  until_it_works all_run
  says "paused"
  "$plumage" resume
  "$plumage" show try-it | grep "It was tried"
  diff <(echo "$before") <(at_login)

  step "Start again what Homebrew's services no longer know"
  for service in plumage-tray plumage plumage-server; do brew services stop "$tap/$service"; done
  nothing_runs
  launch
  until_it_works all_run
  if systemctl --user is-enabled "${units[@]}" | grep -x enabled; then
    echo "Starting Plumage made a service start at every login" >&2
    exit 1
  fi
  pgrep -x plumage-tray
  brew services stop "$tap/plumage-tray"
fi
for service in plumage plumage-server; do brew services stop "$tap/$service"; done
if pgrep -fl 'plumage-(roost|relay|server|tray|desktop|claude|codex)'; then
  echo "The programs above still run after their services were stopped" >&2
  exit 1
fi
tail -n 1 "$logs/plumage-roost.log" | grep "stopping"
