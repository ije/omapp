# Makes animated.gif, animated.png and animated.webp: 8×8 frames of red (0 ms), green (200 ms), and green with a
# blue left half (300 ms), in two plays.
from PIL import Image

red, green = Image.new('RGB', (8, 8), (255, 0, 0)), Image.new('RGB', (8, 8), (0, 255, 0))
half = green.copy()
half.paste((0, 0, 255), (0, 0, 4, 8))
frames = [red, green, half]
# The GIF count is the plays after the first.
red.save('animated.gif', save_all=True, append_images=frames[1:], duration=[0, 200, 300], loop=1)
red.save('animated.png', save_all=True, append_images=frames[1:], duration=[0, 200, 300], loop=2)
red.save('animated.webp', save_all=True, append_images=frames[1:], duration=[0, 200, 300], loop=2, lossless=True)
