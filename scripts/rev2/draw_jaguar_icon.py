"""Draws the Atari Jaguar controller for assets/consoles (the icon set used there has none).

Usage: draw_jaguar_icon.py assets/consoles/Jaguar.png
"""
import sys

from PIL import Image, ImageDraw
S=4; W,H=600*S,600*S
im=Image.new("RGBA",(W,H),(0,0,0,0)); d=ImageDraw.Draw(im)
def r(x,y,w,h,rad,fill,outline=None,width=0):
    d.rounded_rectangle([x*S,y*S,(x+w)*S,(y+h)*S],rad*S,fill=fill,outline=outline,width=width*S)
def c(x,y,rr,fill,outline=None,width=0):
    d.ellipse([(x-rr)*S,(y-rr)*S,(x+rr)*S,(y+rr)*S],fill=fill,outline=outline,width=width*S)
OUT=(32,32,36,255); BODY=(74,74,80,255); BODY2=(58,58,64,255); HI=(96,96,104,255)
# body: wide top with two grips, keypad block below
r(60,150,480,170,46,BODY,OUT,6)
d.polygon([(150*S,300*S),(450*S,300*S),(420*S,470*S),(180*S,470*S)],fill=BODY)
r(176,290,248,186,22,BODY,OUT,6)
d.rectangle([182*S,280*S,418*S,318*S],fill=BODY)
r(72,160,456,26,13,HI)                       # top highlight
# d-pad
c(150,238,58,BODY2,OUT,5)
r(132,196,36,84,6,(28,28,32,255)); r(108,220,84,36,6,(28,28,32,255))
c(150,238,8,(60,60,66,255))
# three red buttons C B A, rising to the right
for x,y in [(372,270),(424,238),(476,206)]:
    c(x,y,25,(206,40,44,255),OUT,5); c(x-6,y-7,7,(240,110,110,255))
# pause / option
r(252,196,40,18,9,(28,28,32,255)); r(308,196,40,18,9,(28,28,32,255))
# overlay / keypad plate
r(196,318,208,140,10,(40,40,46,255))
for row in range(4):
    for col in range(3):
        r(210+col*62,328+row*31,56,23,6,(150,150,158,255) if row<3 else (120,120,128,255))
out=im.resize((600,600),Image.LANCZOS); out.save(sys.argv[1])
