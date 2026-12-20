"""Render the Android launcher, monochrome, splash icon and splash logo PNGs from the SVG masters in assets/brand.

Needs resvg_py and Pillow (not part of the build). Usage: python3 scripts/make-android-art.py [BRAND_DIR] [OUT_DIR]
Then copy: {mdpi..xxxhdpi}_foreground/_monochrome.png -> res/mipmap-*/ic_launcher_foreground/monochrome.png;
splash_icon_*.png and splash_logo_*.png -> res/drawable-xxhdpi|xxxhdpi/splash_icon|splash_logo.png.
"""
import re, io, sys, os, math
import resvg_py
from PIL import Image
B=sys.argv[1] if len(sys.argv)>1 else 'assets/brand'; OUT=sys.argv[2] if len(sys.argv)>2 else 'android-art-out'; os.makedirs(OUT,exist_ok=True)
def rd(n): return open(f'{B}/RabbitHole-{n}.svg').read()
def inner(svg):
    return svg[svg.index('</title>')+8:svg.rindex('</svg>')]
def render(svg,w,h=None):
    return Image.open(io.BytesIO(bytes(resvg_py.svg_to_bytes(svg_string=svg,width=w,height=h or w)))).convert('RGBA')
def wrap(content,vb,w):
    x,y,s=vb; return f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{w}" viewBox="{x} {y} {s} {s}">{content}</svg>'
def geom(content):
    # symbol coords in 256 box; find farthest opaque radius from its bbox center
    im=render(wrap(content,(0,0,256),2048),2048); a=im.split()[3].point(lambda v:255 if v>20 else 0)
    bx=a.getbbox(); cx=(bx[0]+bx[2])/2/8; cy=(bx[1]+bx[3])/2/8
    px=a.load(); R=0
    for y in range(0,2048,2):
        for x in range(0,2048,2):
            if px[x,y]: R=max(R,math.hypot(x/8-cx,y/8-cy))
    return cx,cy,R,bx
def layer(content,L,frac,mono=False):
    cx,cy,R,_=geom(content)
    h=R/frac   # half-size of the layer in symbol units
    if mono:
        content=re.sub(r'stroke="#[0-9A-Fa-f]{6}"','stroke="#FFFFFF"',content); content=re.sub(r' opacity="[0-9.]+"',' opacity="1"',content)
    return render(wrap(content,(cx-h,cy-h,2*h),L),L)
SAFE=33/108     # farthest stroke point from the layer centre: reaches the 66dp adaptive-icon safe zone circle (radius 33dp of 108dp); the Void background supplies the clear space
full=inner(rd('symbol')); small=inner(rd('symbol-small'))
for n,c in(('full',full),('small',small)): print(n,geom(c))
dens={'mdpi':108,'hdpi':162,'xhdpi':216,'xxhdpi':324,'xxxhdpi':432}
for d,L in dens.items():
    c=small if d in('mdpi','hdpi') else full
    cx,cy,R,_=geom(c);
    # R must be SAFE of the layer size (2h) -> half-size h = R/(2*SAFE)
    h=R/(2*SAFE)
    for kind,mono in(('foreground',False),('monochrome',True)):
        cc=c
        if mono: cc=re.sub(r'stroke="#[0-9A-Fa-f]{6}"','stroke="#FFFFFF"',c); cc=re.sub(r' opacity="[0-9.]+"',' opacity="1"',cc)
        render(wrap(cc,(cx-h,cy-h,2*h),L),L).save(f'{OUT}/{d}_{kind}.png',optimize=True)
# splash icon (Android 12): symbol alone, 288dp canvas, bounding circle radius 88dp of 288
cx,cy,R,_=geom(full); h=R/(2*(88/288))
for d,L in(('xxhdpi',864),('xxxhdpi',1152)):
    render(wrap(full,(cx-h,cy-h,2*h),L),L).save(f'{OUT}/splash_icon_{d}.png',optimize=True)
# legacy-pre12 splash lockup from the mobile splash
s=rd('splash-mobile'); s=re.sub(r'<ellipse[^>]*/>','',s); s=re.sub(r'<rect[^>]*/>','',s)
big=render(s,1080,1920); bb=big.split()[3].point(lambda v:255 if v>8 else 0).getbbox(); print('splash bbox',bb)
clear=(bb[2]-bb[0])//8  # 1/8 of symbol width approx (symbol ~ content width)
crop=(bb[0]-clear,bb[1]-clear,bb[2]+clear,bb[3]+clear)
print('crop',crop)
# render at higher res using viewBox crop so edges are crisp
cw,ch=crop[2]-crop[0],crop[3]-crop[1]
for d,W in(('xxhdpi',780),('xxxhdpi',1040)):   # 260dp wide
    Hh=round(W*ch/cw)
    svg=s.replace('viewBox="0 0 1080 1920"',f'viewBox="{crop[0]} {crop[1]} {cw} {ch}"').replace('width="1080" height="1920"',f'width="{W}" height="{Hh}"')
    render(svg,W,Hh).save(f'{OUT}/splash_logo_{d}.png',optimize=True); print(d,W,Hh)
