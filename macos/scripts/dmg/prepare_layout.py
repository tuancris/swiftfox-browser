"""Regenerate FinderLayout.dsstore with ds-store and mac-alias installed.

The release build uses the resulting asset directly and needs no Python packages.
Keep the volume name in sync with scripts/build.sh.
"""

from datetime import datetime, timezone
from pathlib import Path

from ds_store import DSStore
from mac_alias import (
    ALIAS_EJECTABLE_DISK,
    ALIAS_HFS_VOLUME_SIGNATURE,
    ALIAS_KIND_FILE,
    ALIAS_NO_CNID,
    Alias,
    TargetInfo,
    VolumeInfo,
)


def main():
    volume_name = "SwiftFox"
    background = "/.background/background.png"
    date = datetime(2001, 1, 1, tzinfo=timezone.utc)
    # This alias uses the volume name and path, so the same layout can be
    # reused for new disk images without mounting them during the build.
    volume = VolumeInfo(
        name=volume_name,
        creation_date=date,
        fs_type=ALIAS_HFS_VOLUME_SIGNATURE,
        disk_type=ALIAS_EJECTABLE_DISK,
        attribute_flags=0,
        fs_id=b"\x00\x00",
        posix_path=f"/Volumes/{volume_name}",
    )
    target = TargetInfo(
        kind=ALIAS_KIND_FILE,
        filename="background.png",
        folder_cnid=ALIAS_NO_CNID,
        cnid=ALIAS_NO_CNID,
        creation_date=date,
        creator_code=bytes(4),
        type_code=bytes(4),
        posix_path=background,
        carbon_path=f"{volume_name}:.background:background.png",
    )
    alias = Alias(volume=volume, target=target)

    layout = Path(__file__).with_name("FinderLayout.dsstore")
    with DSStore.open(str(layout), "w+") as finder:
        root = finder["."]
        root["vSrn"] = ("long", 1)
        root["icvl"] = ("type", "icnv")
        root["bwsp"] = {
            "WindowBounds": "{{240, 180}, {560, 264}}",
            "ContainerShowSidebar": False,
            "ShowSidebar": False,
            "ShowToolbar": False,
            "ShowPathbar": False,
            "ShowStatusBar": False,
            "ShowTabView": False,
        }
        root["icvp"] = {
            "viewOptionsVersion": 1,
            "arrangeBy": "none",
            "iconSize": 100.0,
            "labelOnBottom": True,
            "showItemInfo": False,
            "showIconPreview": True,
            "textSize": 13.0,
            "gridSpacing": 100.0,
            "gridOffsetX": 0.0,
            "gridOffsetY": 0.0,
            "backgroundType": 2,
            "backgroundImageAlias": alias.to_bytes(),
            "backgroundColorRed": 1.0,
            "backgroundColorGreen": 1.0,
            "backgroundColorBlue": 1.0,
        }
        finder["SwiftFox.app"]["Iloc"] = (150, 122)
        finder["Applications"]["Iloc"] = (410, 122)


if __name__ == "__main__":
    main()
