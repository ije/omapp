# Makes p3.jpg and p3.png, 4×3 pure green in Display P3 with that profile embedded, srgb.jpg, the same pixels with an
# sRGB profile, and rotated.png, 8×4 blue with the EXIF orientation 6 in an eXIf chunk. Runs on macOS, which has
# the profiles.
from PIL import Image
profiles = '/System/Library/ColorSync/Profiles/'
p3, srgb = [open(profiles + name, 'rb').read() for name in ['Display P3.icc', 'sRGB Profile.icc']]
green = Image.new('RGB', (4, 3), (0, 255, 0))
green.save('p3.jpg', quality=95, subsampling=0, icc_profile=p3)
green.save('p3.png', icc_profile=p3)
green.save('srgb.jpg', quality=95, subsampling=0, icc_profile=srgb)
exif = Image.Exif()
exif[0x0112] = 6
Image.new('RGB', (8, 4), (0, 0, 255)).save('rotated.png', exif=exif.tobytes())
