# The LightLine film

For the next change: render only what changes. `r.use_border` with the area around the name took 5 s a frame instead of 35, and the old frames kept the rest.

The scene of the 6-second film at the top of the website, in Blender 5.3.1 as a Python module.

    python3.13 -m venv v && v/bin/pip install bpy==5.3.1 pillow numpy
    v/bin/python film.py frames 1920 1080 10 1:188:1 30      # folder, size, samples, first:last:step, frames a second
    v/bin/python finish.py frames done                       # glow and grain

Frames that exist are skipped, so it can go on after a stop. About 20-35 s a frame on 4 cores without a graphics card.

For the website (the same twice, with scale=-2:720 for the small ones; the last frame is end.webp, quality 86):

    C="-color_primaries bt709 -color_trc bt709 -colorspace bt709 -color_range tv"
    V="scale=-2:1080:flags=lanczos:out_color_matrix=bt709:out_range=tv"
    ffmpeg -framerate 30 -i done/%04d.png -vf "$V,format=yuv420p" -c:v libx264 -preset veryslow -crf 23 $C -movflags +faststart 1080.mp4
    ffmpeg -framerate 30 -i done/%04d.png -vf "$V,format=yuv420p10le" -c:v libsvtav1 -preset 4 -crf 34 $C 1080.webm

- editor.png: LightLine v0.23.0 on Linux at double size. For the Windows look, replace it with a capture of the same size and layout.
- share-picture.html: the layout of site/og.png (1200 x 630). It needs film.png (the last frame) and the website's two fonts beside it.
- The project README's picture (`design/screens/readme.webp`) is the last frame without the floor's reflection, cut at 918 px: in `film.py`, set `visible_glossy = False` on everything but the floor and the wall.
- inter-800.ttf: Inter by Rasmus Andersson, SIL Open Font License 1.1, only the weight the name needs.
