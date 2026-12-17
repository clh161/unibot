# Usage: python3 make_icon.py OUT.png            (released app: sky-to-violet)
#        python3 make_icon.py OUT.png --dev FONT  (dev builds: amber with a DEV badge)
import sys
from PIL import Image, ImageDraw, ImageFilter, ImageChops, ImageFont
S=4; N=1024*S
DEV="--dev" in sys.argv
def lerp(a,b,t): return tuple(int(a[i]+(b[i]-a[i])*t) for i in range(3))
A=(0x38,0xbd,0xf8); B=(0xa8,0x55,0xf7)
if DEV: A=(0xfb,0xbf,0x24); B=(0xea,0x58,0x0c)
import numpy as np
yy,xx=np.mgrid[0:N,0:N].astype(np.float32)
t=((xx+yy)/(2*N-2))[...,None]
bg=Image.fromarray((np.array(A)*(1-t)+np.array(B)*t).astype(np.uint8),"RGB")
x0=100*S; x1=924*S; r=185*S
mask=Image.new("L",(N,N),0); ImageDraw.Draw(mask).rounded_rectangle((x0,x0,x1,x1),r,fill=255)
out=Image.new("RGBA",(N,N),(0,0,0,0))
# drop shadow
sh=Image.new("L",(N,N),0); ImageDraw.Draw(sh).rounded_rectangle((x0,x0+12*S,x1,x1+12*S),r,fill=90)
sh=sh.filter(ImageFilter.GaussianBlur(18*S))
out.paste(Image.new("RGBA",(N,N),(20,10,50,255)),(0,0),sh)
out.paste(bg.convert("RGBA"),(0,0),mask)
# top sheen
sheen=Image.new("L",(N,N),0); ImageDraw.Draw(sheen).ellipse((-300*S,-900*S,1324*S,480*S),fill=34)
sheen=ImageChops.multiply(sheen.filter(ImageFilter.GaussianBlur(90*S)),mask)
out.paste(Image.new("RGBA",(N,N),(255,255,255,255)),(0,0),sheen)
# robot glyph
gl=Image.new("L",(N,N),0); d=ImageDraw.Draw(gl)
def R(*b): return tuple(v*S for v in b)
d.rounded_rectangle(R(282,400,742,760),70*S,fill=255)        # head
d.rounded_rectangle(R(232,520,282,640),20*S,fill=255)         # ears
d.rounded_rectangle(R(742,520,792,640),20*S,fill=255)
d.rounded_rectangle(R(492,300,532,400),20*S,fill=255)         # antenna
d.ellipse(R(470,250,554,334),fill=255)
# glyph shadow
gs=gl.filter(ImageFilter.GaussianBlur(14*S)).point(lambda v:v*45//255)
gs=ImageChops.offset(gs,0,14*S)
out.paste(Image.new("RGBA",(N,N),(30,20,80,255)),(0,0),ImageChops.multiply(gs,mask))
out.paste(Image.new("RGBA",(N,N),(255,255,255,255)),(0,0),gl)
# face: eyes + smile in gradient colour (cut-outs show background)
face=Image.new("L",(N,N),0); f=ImageDraw.Draw(face)
f.ellipse(R(372,505,452,585),fill=255); f.ellipse(R(572,505,652,585),fill=255)
f.rounded_rectangle(R(437,650,587,682),16*S,fill=255)
out.paste(bg.convert("RGBA"),(0,0),face)
if DEV:
    # "DEV" ribbon across the bottom of the tile, clipped to its corners
    font=ImageFont.truetype(sys.argv[sys.argv.index("--dev")+1],150*S)
    band=Image.new("L",(N,N),0); ImageDraw.Draw(band).rectangle(R(100,790,924,924),fill=255)
    band=ImageChops.multiply(band,mask)
    out.paste(Image.new("RGBA",(N,N),(24,24,27,255)),(0,0),band)
    txt=Image.new("L",(N,N),0)
    ImageDraw.Draw(txt).text((512*S,857*S),"DEV",font=font,fill=255,anchor="mm")
    out.paste(Image.new("RGBA",(N,N),(0xfb,0xbf,0x24,255)),(0,0),txt)
out=out.resize((1024,1024),Image.LANCZOS)
out.save(sys.argv[1])
