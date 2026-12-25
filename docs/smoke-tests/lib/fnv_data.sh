# shellcheck shell=bash
# Vanilla view of a modded Fallout: New Vegas install, for gates and benches (#8110).
#
# Loose files beside the plugin outrank every archive (#6200), so a gate run against a
# modded install measures the mods. `use_vanilla_fnv [games_root]` leaves an install with
# no loose meshes or textures alone; otherwise it builds a folder of links to the official
# plugins and archives (nothing is copied, the install is not touched) and points
# BYROREDUX_FNV_DATA at it. The view is a whole games root, the other games linked
# through, so BYROREDUX_GAMES_ROOT (`--game fnv`) and BYROREDUX_GAMES_DIR point at it too.
# A BYROREDUX_FNV_DATA you set yourself is always used as is.
#
# Call it before the script reads any of those three variables.

_FNV_REPO="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)"

_fnv_has_loose_assets() {
    local dir
    for dir in "$1"/[Mm][Ee][Ss][Hh][Ee][Ss] "$1"/[Tt][Ee][Xx][Tt][Uu][Rr][Ee][Ss]; do
        [[ -d "$dir" && -n "$(find -L "$dir" -type f -print -quit 2>/dev/null)" ]] && return 0
    done
    return 1
}

# Link what the official game installs from <install>/Data into <view>/Fallout New Vegas.
_fnv_build_view() {
    local data="$1" view="$2" install out stem file rel manifest deployed=""
    install="$(dirname -- "$data")"
    out="$view/Fallout New Vegas/Data"
    mkdir -p -- "$out"
    # Only links are ever made here, so only links are cleared.
    find "$view" -maxdepth 1 -type l -delete
    find "$view/Fallout New Vegas" -type l -delete

    for file in "$(dirname -- "$install")"/*; do
        [[ -d "$file" && "${file##*/}" != "Fallout New Vegas" ]] && ln -s -- "$file" "$view/"
    done

    for file in "$install"/*.ini; do
        [[ -f "$file" ]] && ln -s -- "$file" "$view/Fallout New Vegas/"
    done
    for stem in FalloutNV DeadMoney HonestHearts OldWorldBlues LonesomeRoad \
        GunRunnersArsenal CaravanPack ClassicPack MercenaryPack TribalPack; do
        for file in "$data/$stem.esm" "$data/$stem.nam" "$data/$stem - "*.bsa; do
            [[ -f "$file" ]] && ln -s -- "$file" "$out/"
        done
    done
    for file in "$data/Fallout - "*.bsa "$data/Update.bsa"; do
        [[ -f "$file" ]] && ln -sfn -- "$file" "$out/"
    done

    # Music and video ship loose with the game. Vortex lists what it added to them.
    manifest="$data/vortex.deployment.json"
    if [[ -f "$manifest" ]]; then
        deployed="$(grep -oE '"relPath"[[:space:]]*:[[:space:]]*"([^"\\]|\\.)*"' "$manifest" \
            | sed -E 's/^"relPath"[[:space:]]*:[[:space:]]*"//; s/"$//; s#\\\\#/#g' \
            | tr '[:upper:]' '[:lower:]')"
    fi
    for rel in Music Video; do
        [[ -d "$data/$rel" ]] || continue
        while IFS= read -r -d '' file; do
            file="${file#"$data"/}"
            if [[ -n "$deployed" ]] && grep -qxF -- "${file,,}" <<<"$deployed"; then
                continue
            fi
            mkdir -p -- "$out/$(dirname -- "$file")"
            ln -s -- "$data/$file" "$out/$file"
        done < <(find -L "$data/$rel" -type f -print0)
    done
}

use_vanilla_fnv() {
    local games_root="${1:-${BYROREDUX_GAMES_ROOT:-${BYROREDUX_GAMES_DIR:-/mnt/data/SteamLibrary/steamapps/common}}}"
    [[ -z "${BYROREDUX_FNV_DATA:-}" ]] || return 0
    local data="$games_root/Fallout New Vegas/Data"
    [[ -f "$data/FalloutNV.esm" ]] && _fnv_has_loose_assets "$data" || return 0

    local view="${BYRO_FNV_VIEW_DIR:-$_FNV_REPO/target/vanilla-fnv}"
    _fnv_build_view "$data" "$view" || return 1
    export BYROREDUX_FNV_DATA="$view/Fallout New Vegas/Data"
    export BYROREDUX_GAMES_ROOT="$view" BYROREDUX_GAMES_DIR="$view"
    echo "fnv: '$data' has loose mods; using the vanilla view '$BYROREDUX_FNV_DATA'" \
        "(set BYROREDUX_FNV_DATA to the install to test it as is)" >&2
}
