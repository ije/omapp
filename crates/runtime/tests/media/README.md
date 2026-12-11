clip.mp4 (H.264 and AAC) and clip.webm (VP9 and Opus) are generated 1 second clips of
64×48 frames with RGB (224, 128, 32) at 10 frames per second and a 440 Hz tone.
tone.mp3 is the same tone alone.
hevc.mp4 is clip.mp4 with HEVC video, made with:

    ffmpeg -f lavfi -i color=c=0xE08020:s=64x48:r=10 -f lavfi -i sine=frequency=440:sample_rate=22050 -t 1 \
      -c:v libx265 -tag:v hvc1 -pix_fmt yuv420p -c:a aac -ac 1 -b:a 16k -movflags +faststart -map_metadata -1 \
      -fflags +bitexact hevc.mp4
switch.mp3 is 0.5 seconds of the tone in stereo at 44.1 kHz followed by 0.5 seconds in mono at 22.05 kHz.
wide.mp4 is 0.3 seconds of the same frames with a 765:4 pixel aspect ratio in the container.
tone.wav is 0.5 seconds of the tone as 16-bit PCM in mono at 8 kHz.
long.mp4 is 4 seconds of the same frames and the tone in mono at 22.05 kHz, made with:

    ffmpeg -f lavfi -i color=c=0xE08020:s=64x48:r=10 -f lavfi -i sine=frequency=440:sample_rate=22050 -t 4 \
      -c:v libx264 -pix_fmt yuv420p -c:a aac -ac 1 -b:a 16k -movflags +faststart -map_metadata -1 -fflags +bitexact long.mp4
turned.mp4 is 0.3 seconds of 64×48 frames, red (224, 32, 32) on the left half and blue (32, 32, 224) on the right, with a
display matrix that turns them 90 degrees clockwise, made with:

    ffmpeg -filter_complex "color=c=0xE02020:s=32x48:r=10[a];color=c=0x2020E0:s=32x48:r=10[b];[a][b]hstack,format=yuv420p" \
      -t 0.3 -c:v libx264 -movflags +faststart -map_metadata -1 -fflags +bitexact plain.mp4
    ffmpeg -display_rotation 270 -i plain.mp4 -c copy -map_metadata -1 turned.mp4
cues.vtt has two WebVTT cues for the first second of clip.mp4.
