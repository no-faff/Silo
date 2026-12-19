#!/usr/bin/env bash
set -euo pipefail

BINARY_NAME="silo"
DESKTOP_FILE="com.nofaff.Silo.desktop"
INSTALL_DIR="${HOME}/.local/bin"
DESKTOP_DIR="${HOME}/.local/share/applications"
DATA_HOME="${XDG_DATA_HOME:-${HOME}/.local/share}"
CONFIG_HOME="${XDG_CONFIG_HOME:-${HOME}/.config}"
CONFIG_DIR="${CONFIG_HOME}/silo"
CONFIG_FILE="${CONFIG_DIR}/config.json"
HOST_LIB_DIR="${HOME}/.local/lib/silo"
# the folders install.sh writes the extension's helper manifest to
MANIFEST_DIRS=("${HOME}/.mozilla/native-messaging-hosts")
PROGRAM="${INSTALL_DIR}/${BINARY_NAME}"

echo "Uninstalling Silo..."

# ask about the settings first, then remove
delete_config=no
if [ -d "${CONFIG_DIR}" ]; then
    if read -rp "Delete config and rules in ${CONFIG_DIR}? [y/N] " answer; then
        if [[ "${answer}" =~ ^[Yy]$ ]]; then
            delete_config=yes
        else
            echo "Config kept."
        fi
    else
        echo ""
        echo "No answer was given, so Silo's settings and rules are kept in ${CONFIG_DIR}."
    fi
fi

# The program does the whole job and reports it. One from before 1.4.1 does
# not know the option and would open a window, and one that no longer starts
# can't do the job: for both, the steps below do it.
if [ -x "${PROGRAM}" ] && grep -qaF -- '--keep-config' "${PROGRAM}" \
    && "${PROGRAM}" --can-uninstall >/dev/null 2>&1; then
    status=0
    if [ "${delete_config}" = yes ]; then
        "${PROGRAM}" --uninstall || status=$?
        rm -rf "${CONFIG_DIR}" || status=1
    else
        "${PROGRAM}" --uninstall --keep-config || status=$?
    fi
    exit "${status}"
fi

# The system's data folders as Silo reads them: whole paths only, the usual
# ones when none is named, and those of Flatpak and Snap browsers
data_dirs() {
    local dirs="" dir
    local IFS=:
    for dir in ${XDG_DATA_DIRS:-}; do
        case "${dir}" in /*) dirs="${dirs}:${dir}" ;; esac
    done
    dirs="${dirs:-:/usr/local/share:/usr/share}"
    echo "${dirs#:}:${HOME}/.local/share/flatpak/exports/share:/var/lib/flatpak/exports/share:/var/lib/snapd/desktop"
}
# xdg-settings sets only a browser whose desktop file is in these
XDG_DATA_DIRS="$(data_dirs)"
export XDG_DATA_DIRS

# Whether a desktop file of this name is there to be opened
installed() {
    local dirs="${DATA_HOME}:${XDG_DATA_DIRS}" dir
    local IFS=:
    for dir in ${dirs}; do
        if [ -f "${dir}/applications/$1" ]; then
            return 0
        fi
    done
    return 1
}

# restore previous default browser if Silo is currently the default
current=$(xdg-settings get default-web-browser 2>/dev/null || true)
# xdg-settings passes over a default whose program has gone, so when Silo's
# entry no longer starts one, what mimeapps.list records is what counts
entry="${DESKTOP_DIR}/${DESKTOP_FILE}"
started=""
if [ -f "${entry}" ]; then
    # Silo's own line: the program, behind env where its path needs quoting
    started=$(sed -n -e 's/^Exec=env /Exec=/' -e 's/^Exec="\([^"]*\)".*/\1/p' -e 's/^Exec=\([^" ][^ ]*\).*/\1/p' "${entry}" | head -1) \
        || started=""
fi
if [ "${current}" != "${DESKTOP_FILE}" ] && ! command -v "${started}" >/dev/null 2>&1; then
    for list in "${CONFIG_HOME}/mimeapps.list" "${DATA_HOME}/applications/mimeapps.list"; do
        [ -f "${list}" ] || continue
        # one that can't be read records nothing that can be known
        listed=$(awk -F= '/^\[/ { defaults = ($0 == "[Default Applications]") }
            defaults && $1 ~ /^x-scheme-handler\/https?$/ { split($2, ids, ";"); print ids[1]; exit }' \
            "${list}" 2>/dev/null) || listed=""
        if [ -n "${listed}" ]; then
            if [ "${listed}" = "${DESKTOP_FILE}" ]; then
                current="${DESKTOP_FILE}"
            fi
            break
        fi
    done
fi
if [ "${current}" = "${DESKTOP_FILE}" ]; then
    previous=""
    if [ -f "${CONFIG_FILE}" ]; then
        # pull previous_default_browser from config without needing jq
        previous=$(grep -o '"previous_default_browser"[[:space:]]*:[[:space:]]*"[^"]*"' "${CONFIG_FILE}" \
            | head -1 | sed 's/.*:.*"\(.*\)"/\1/' || true)
    fi

    # Where the desktop has no setting for it, xdg-settings is the way to
    # choose a default, so it is offered wherever it is installed
    by_hand=no
    if command -v xdg-settings >/dev/null 2>&1; then
        by_hand=yes
    fi
    if [ -z "${previous}" ]; then
        if [ "${by_hand}" = yes ]; then
            echo "No previous default browser recorded. Choose one in your system's settings, or run: xdg-settings set default-web-browser <browser>.desktop"
        else
            echo "No previous default browser recorded. Choose one in your system's settings."
        fi
    elif installed "${previous}"; then
        echo "Restoring default browser to ${previous}"
        if [ "${by_hand}" = no ]; then
            echo "Silo could not change your default browser, as xdg-settings isn't installed. Choose one in your system's settings."
        elif ! xdg-settings set default-web-browser "${previous}" 2>/dev/null; then
            echo "Silo could not change your default browser. Choose one in your system's settings."
        fi
    elif [ "${by_hand}" = yes ]; then
        echo "${previous}, your default browser before Silo, is no longer installed. Choose a default browser in your system's settings, or run: xdg-settings set default-web-browser <browser>.desktop"
    else
        echo "${previous}, your default browser before Silo, is no longer installed. Choose one in your system's settings."
    fi
fi

# Removes a file or folder that is there, and fails where it is left. What is
# not there is not tried: a read-only file system refuses to remove even that
remove() {
    if [ -e "$1" ] || [ -L "$1" ]; then
        rm -rf -- "$1"
    fi
}

# Each removal goes on past one that fails, whose own message says why, so
# that one thing left does not leave the rest
kept=no

# the program a link leads to goes too, and the link stays while it does
left=""
if [ -L "${PROGRAM}" ] && [ -e "${PROGRAM}" ]; then
    target="$(readlink -f "${PROGRAM}")"
    rm -f -- "${target}" || left="${target}"
fi
if [ -z "${left}" ]; then
    remove "${PROGRAM}" || left="${PROGRAM}"
fi

for data in "${DATA_HOME}" "${HOME}/.local/share"; do
    remove "${data}/applications/${DESKTOP_FILE}" || kept=yes
    remove "${data}/icons/hicolor/128x128/apps/com.nofaff.Silo.png" || kept=yes
done
lists=("${CONFIG_HOME}/mimeapps.list" "${DATA_HOME}/applications/mimeapps.list")
if [ "${DESKTOP_DIR}" != "${DATA_HOME}/applications" ]; then
    lists+=("${DESKTOP_DIR}/mimeapps.list")
fi
unchanged=no
for list in "${lists[@]}"; do
    # one that can't be read is left, as nothing is known of what it names
    if [ -f "${list}" ] && grep -qF "${DESKTOP_FILE}" "${list}" 2>/dev/null; then
        # take Silo out of each line that names it, and drop a line left empty.
        # A list linked into a read-only folder, as home-manager links it,
        # can't be changed, and the line below says so in place of sed
        if ! sed -i --follow-symlinks '/com\.nofaff\.Silo\.desktop/{s/com\.nofaff\.Silo\.desktop;\{0,1\}//g;/=$/d}' "${list}" 2>/dev/null; then
            unchanged=yes
            if [ -L "${list}" ]; then
                where="${list}, a link to $(readlink -f "${list}"),"
            else
                where="${list},"
            fi
            echo "Silo could not change ${where} which can't be written, so it may still name Silo as your default browser. Take Silo out of that file, or out of whatever writes it."
        fi
    fi
done

for folder in "${MANIFEST_DIRS[@]}"; do
    manifest="${folder}/com.nofaff.silo.json"
    # a manifest that starts something else is not ours to remove
    if [ -f "${manifest}" ] && grep -qF "\"${HOST_LIB_DIR}/" "${manifest}"; then
        remove "${manifest}" || kept=yes
    fi
done
remove "${HOST_LIB_DIR}" || kept=yes
update-desktop-database "${DESKTOP_DIR}" 2>/dev/null || true

if [ "${delete_config}" = yes ]; then
    if remove "${CONFIG_DIR}"; then
        echo "Config deleted."
    else
        kept=yes
    fi
fi

if [ -n "${left}" ]; then
    echo "Silo's program, ${left}, could not be removed."
    exit 1
fi
if [ "${kept}" = yes ]; then
    exit 1
fi
echo "Silo uninstalled."
if [ "${unchanged}" = yes ]; then
    exit 1
fi
