#!/bin/sh
# Called after an interactive build. Keep the signed bundle intact on a declined move.
set -eu
app=$1
folder=$2
destination=$folder/${app##*/}

if [ -e "$destination" ] || [ -L "$destination" ]; then
    echo "$destination already exists. The new build is in $app."
    exit 0
fi

printf 'Move %s to %s? [y/N] ' "${app##*/}" "$folder"
if ! read -r answer; then
    echo
    exit 0
fi
case "$answer" in
    [Yy]|[Yy][Ee][Ss])
        if [ -d "$folder" ] && mv -n "$app" "$folder/" && [ ! -e "$app" ]; then
            echo "Installed $destination"
        else
            echo "Could not move $app. You can move it to $folder in Finder." >&2
            exit 1
        fi
        ;;
esac
