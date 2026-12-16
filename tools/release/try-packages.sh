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

clean_up() {
  local failed=$?
  set +e
  step "Clean up"
  [[ $failed == 0 ]] || tail -n 40 "$logs"/plumage-{server,roost}.log
  brew services stop "$tap/plumage"
  brew services stop "$tap/plumage-server"
  if [[ $(uname) == Darwin ]]; then pkill -x Plumage; fi
  [[ $(uname) != Darwin ]] || brew uninstall --cask --zap --force "$tap/plumage-app"
  brew uninstall --force "$tap/plumage-server" "$tap/plumage"
  brew untrust "$tap"
  rm -rf "${release%/*}"
  rm -rf "${taps:?}/${tap%/*}" "$board" "$data" "$settings/plumage.env" "$logs"/plumage-{server,roost}.log
  exit "$failed"
}

until_it_works() {
  for _ in $(seq 50); do
    if "$@" > /dev/null 2>&1; then return; fi
    sleep 0.2
  done
  "$@"
}

trap clean_up EXIT
version=$(basename "$dist"/plumage-*-aarch64-apple-darwin.tar.gz | cut -d- -f2)
tapped=$taps/${tap/\//\/homebrew-}
release=$(mktemp -d)/v$version
mkdir -p "$tapped/scripts" "$release"
cp "$dist"/*.tar.gz "$dist"/*.zip "$release/"
cp "$generator" "$tapped/scripts/"
(cd "$release" && shasum -a 256 -- *.tar.gz *.zip) > "$tapped/SHA256SUMS"
python3 "$tapped/scripts/write-plumage.py" "$version" "$tapped/SHA256SUMS" --url "file://${release%/*}/v#{version}" --tap "$tap"

brew trust "$tap"

step "Style and audit"
brew style "$tap"
brew audit --strict --formula "$tap/plumage" "$tap/plumage-server"
[[ $(uname) != Darwin ]] || brew audit --strict --cask "$tap/plumage-app"

step "Install and test"
brew install --include-test "$tap/plumage" "$tap/plumage-server"
brew test "$tap/plumage" "$tap/plumage-server"
started=$(brew services list --json | jq -r '.[] | select((.name | startswith("plumage")) and .status != "none") | .name')
[[ -z $started ]] || { echo "Installing started a service: $started" >&2; exit 1; }

step "Run both services, restart them, and stop them"
plumage=$(brew --prefix)/bin/plumage
brew services run "$tap/plumage-server"
brew services run "$tap/plumage"
until_it_works "$plumage" board
until_it_works "$plumage" plumes
"$plumage" add try-it --title "Try it" --outcome "It was tried" --repo one
"$plumage" spawn tawny --harness claude --repo another --remote /nowhere
if [[ $(uname) == Linux ]] && systemctl --user is-enabled sh.brew.plumage sh.brew.plumage-server; then
  echo "\`brew services run\` made a service start at every login" >&2
  exit 1
fi
for service in plumage plumage-server; do brew services stop "$tap/$service"; done
grep "found no harness" "$logs/plumage-roost.log"
harnesses=${release%/*}/harnesses
mkdir -p "$settings" "$harnesses"
install -m 755 /dev/null "$harnesses/claude-agent-acp"
printf 'PATH=%s\n' "$harnesses:$PATH" > "$settings/plumage.env"
chmod 600 "$settings/plumage.env"
for service in plumage-server plumage; do brew services run "$tap/$service"; done
until_it_works "$plumage" board
until_it_works "$plumage" plumes
"$plumage" show try-it | grep "It was tried"
"$plumage" plumes | tee /dev/stderr | grep "tawny.*another"
test -s "$board/plumage.db"
grep "found these harnesses: claude" "$logs/plumage-roost.log"
cat "$logs"/plumage-{server,roost}.log

step "Remove the plume, and use its name again"
"$plumage" remove tawny
"$plumage" plumes | grep "no plumes here yet"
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
fi

brew services stop "$tap/plumage"
brew services stop "$tap/plumage-server"
if pgrep -fl 'plumage-(roost|relay|server)'; then
  echo "The programs above still run after their services were stopped" >&2
  exit 1
fi
tail -n 1 "$logs/plumage-roost.log" | grep "stopping"
