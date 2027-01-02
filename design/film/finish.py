# Adds the glow (not on the name) and a little grain: python finish.py FRAMES OUT
import os,sys,glob,numpy as np
from PIL import Image, ImageFilter, ImageChops, ImageDraw
src,dst=sys.argv[1:3]; os.makedirs(dst,exist_ok=True)
for f in sorted(glob.glob(src+'/0*.png')):
    im=Image.open(f).convert('RGB'); k=im.height/1080; hi=im.point(lambda v:max(0,v-120)*255//135); n=int(os.path.basename(f)[:4])
    if n>=150: ImageDraw.Draw(hi).rectangle([v*k for v in (1215,715,1835,885)],fill=0)   # the name, from frame 150 at 30 fps
    for rad,a in ((10.7,.55),(45,.5)): im=ImageChops.screen(im,hi.filter(ImageFilter.GaussianBlur(rad*im.height/720)).point(lambda v,a=a:int(v*a)))
    x=np.asarray(im,dtype=np.float32)+np.random.default_rng(n).normal(0,.7,(im.height,im.width,1)); Image.fromarray(np.clip(x+.5,0,255).astype('uint8')).save(f'{dst}/{os.path.basename(f)}')
