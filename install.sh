#!/usr/bin/env bash
set -euo pipefail

BINARY_NAME="silo"
DESKTOP_FILE="com.nofaff.Silo.desktop"
INSTALL_DIR="${HOME}/.local/bin"
DESKTOP_DIR="${HOME}/.local/share/applications"
HOST_LIB_DIR="${HOME}/.local/lib/silo"
FIREFOX_NMH_DIR="${HOME}/.mozilla/native-messaging-hosts"

echo "Installing Silo..."

# Copy binary. It is written beside the old one and moved into place: a running
# program can't be written into, so copying over it fails while Silo is open
mkdir -p "${INSTALL_DIR}"
# where the program is a link, the file it leads to is the one replaced
if ! target=$(readlink -f "${INSTALL_DIR}/${BINARY_NAME}"); then
    echo "Silo was not installed: ${INSTALL_DIR}/${BINARY_NAME} is a link to $(readlink "${INSTALL_DIR}/${BINARY_NAME}"), which can't be followed. Put back what it points to, or delete the link, then run ./install.sh again."
    exit 1
fi
if [ -d "${target}" ]; then
    echo "Silo was not installed: ${target} is a folder, where the program goes. Move it away, then run ./install.sh again."
    exit 1
fi
trap 'rm -f "${target}.new"' EXIT
# a Silo that is open goes on running the old program until it is closed
still_open=no
for exe in /proc/[0-9]*/exe; do
    # Linux marks the path of a program replaced since it started
    running=$(readlink "${exe}" 2>/dev/null || true)
    if [ "${running% (deleted)}" = "${target}" ]; then
        still_open=yes
    fi
done
cp "${BINARY_NAME}" "${target}.new"
chmod +x "${target}.new"
mv -f "${target}.new" "${target}"

# Install .desktop file, substituting the correct binary path
mkdir -p "${DESKTOP_DIR}"
# find the .desktop file (works from both repo root and release tarball)
if [ -f "data/${DESKTOP_FILE}" ]; then
    DESKTOP_SRC="data/${DESKTOP_FILE}"
elif [ -f "${DESKTOP_FILE}" ]; then
    DESKTOP_SRC="${DESKTOP_FILE}"
else
    echo "Error: could not find ${DESKTOP_FILE}"
    exit 1
fi
# a path with a space in it has to be quoted to stay one word
exec_word="${INSTALL_DIR}/${BINARY_NAME}"
# behind env, as xdg-settings takes the line's first word without its quotes
case "${exec_word}" in *" "*) exec_word="env \"${exec_word}\"" ;; esac
sed "s|^Exec=silo |Exec=${exec_word} |" \
    "${DESKTOP_SRC}" > "${DESKTOP_DIR}/${DESKTOP_FILE}"

# Install icon
ICON_SRC="data/icons/hicolor/128x128/apps/com.nofaff.Silo.png"
ICON_DIR="${HOME}/.local/share/icons/hicolor/128x128/apps"
if [ -f "${ICON_SRC}" ]; then
    mkdir -p "${ICON_DIR}"
    cp "${ICON_SRC}" "${ICON_DIR}/com.nofaff.Silo.png"
    gtk-update-icon-cache "${HOME}/.local/share/icons/hicolor" 2>/dev/null || true
fi

# Update desktop database
update-desktop-database "${DESKTOP_DIR}" 2>/dev/null || true

# Install native messaging host for browser extensions
HOST_SRC="native-host/silo-host.py"
FIREFOX_MANIFEST_SRC="native-host/com.nofaff.silo.firefox.json"
if [ -f "${HOST_SRC}" ] && [ -f "${FIREFOX_MANIFEST_SRC}" ]; then
    mkdir -p "${HOST_LIB_DIR}"
    cp "${HOST_SRC}" "${HOST_LIB_DIR}/silo-host.py"
    chmod +x "${HOST_LIB_DIR}/silo-host.py"

    mkdir -p "${FIREFOX_NMH_DIR}"
    sed "s|SILO_HOST_PATH|${HOST_LIB_DIR}/silo-host.py|" \
        "${FIREFOX_MANIFEST_SRC}" > "${FIREFOX_NMH_DIR}/com.nofaff.silo.json"
    echo "Installed native messaging host for Firefox"
fi

echo "Installed to ${INSTALL_DIR}/${BINARY_NAME}"
if [ "${still_open}" = yes ]; then
    echo "Silo is still open from before the upgrade. Close its window so that links open in the new version."
fi

# Check if the install directory is in PATH
case ":${PATH}:" in
    *":${INSTALL_DIR}:"*) ;;
    *) echo ""
       echo "Warning: ${INSTALL_DIR} is not in your PATH."
       echo "Add it to your shell profile, or run Silo using the full path:"
       echo "  ${INSTALL_DIR}/${BINARY_NAME}"
       echo "" ;;
esac

echo ""
echo "To set Silo as your default browser, run:"
echo "  silo"
echo ""
echo "Or set it manually:"
echo "  xdg-settings set default-web-browser ${DESKTOP_FILE}"
