"""Renders assets/icon.svg into the formats each system wants. Run after changing the SVG."""
import pathlib
import gi
gi.require_version("GdkPixbuf", "2.0")
from gi.repository import GdkPixbuf
from PIL import Image

assets = pathlib.Path(__file__).resolve().parent.parent / "assets"

def render(size):
    p = GdkPixbuf.Pixbuf.new_from_file_at_size(str(assets / "icon.svg"), size, size)
    return Image.frombytes("RGBA", (size, size), p.get_pixels(), "raw", "RGBA", p.get_rowstride())

big = render(1024)
render(512).save(assets / "icon.png")
sizes = [16, 24, 32, 48, 64, 128, 256]
render(256).save(assets / "icon.ico", sizes=[(s, s) for s in sizes], append_images=[render(s) for s in sizes[:-1]])
big.save(assets / "icon.icns", append_images=[render(s) for s in (16, 32, 64, 128, 256, 512)])
