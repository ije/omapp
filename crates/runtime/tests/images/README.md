The sample files are generated 4×3 images with RGB (32, 128, 224). sample.ico is
16×12, because macOS ImageIO skips icons narrower than 16 pixels.
alpha.avif has alpha 85; the other samples are opaque. gray.jpg and cmyk.jpg
use the same color, because zune-jpeg decodes them without its BGRA output.

corrupt-base.avif comes from avif-decode 3.0.0's tests/data/tiny.avif.
Its BSD-3-Clause license is in AVIF-LICENSE. The regression test flips byte 280
to check that a damaged AV1 frame returns an error with rav1d. ImageIO draws it
as transparent pixels.

rotated.jpg is 8×4 with the EXIF orientation 6. Its left half is green above red,
and its right half is blue. Pillow made it:
`exif = Image.Exif(); exif[0x0112] = 6; image.save('rotated.jpg', quality=95, subsampling=0, exif=exif.tobytes(), optimize=True)`.

animated.gif, animated.png and animated.webp are 8×8 animations that `animated.py` makes with Pillow: red for 0 ms,
green for 200 ms, and green with a blue left half for 300 ms, in two plays.

p3.jpg and p3.png are 4×3 pure green in Display P3 with that ICC profile, and srgb.jpg is the same pixels with an
sRGB profile. rotated.png is 8×4 blue with the EXIF orientation 6 in an `eXIf` chunk. `profiles.py` makes them on
macOS, which has the profiles. rotated.avif is 8×4 blue with a green left quarter and an `irot` of 270°, which
Pillow wrote for the EXIF orientation 6.
