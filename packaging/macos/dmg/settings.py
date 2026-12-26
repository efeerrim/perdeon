# The window of the disk image: Perdeon on the left, the Applications folder on the right.
# Read by dmgbuild; build-app-dmg.sh passes `app` (the finished bundle) and `here` (this folder).
app = defines["app"]  # noqa: F821
here = defines["here"]  # noqa: F821

format = "UDZO"
filesystem = "HFS+"
files = [app]
symlinks = {"Applications": "/Applications"}
icon = here + "/../Perdeon.icns"
# background.svg, drawn 640 and 1280 pixels wide with rsvg-convert and joined with
# `tiffutil -cathidpicheck`, so it is sharp on Retina screens too.
background = here + "/background.tiff"

default_view = "icon-view"
# 28 points more than the picture: the title bar.
window_rect = ((200, 160), (640, 448))
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
arrange_by = None
icon_size = 112
text_size = 13
label_pos = "bottom"
icon_locations = {"Perdeon.app": (170, 160), "Applications": (470, 160)}
