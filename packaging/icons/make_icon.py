"""Genera el ícono de la app (PNG 1024 y 256, e .ico) en la carpeta indicada.

Uso: python3 packaging/icons/make_icon.py packaging/icons   (requiere Pillow)
"""
from PIL import Image, ImageDraw
import sys
out=sys.argv[1]
S=1024; SS=4; B=S*SS
a=(0x12,0xc2,0xa4); b=(0x1d,0x4e,0xd8)  # verde azulado -> azul
grad=Image.new("RGB",(B,B))
# degradado diagonal rápido: una tira y se estira
strip=Image.new("RGB",(2*B,1))
for x in range(2*B):
    t=x/(2*B-1); strip.putpixel((x,0),tuple(int(a[i]+(b[i]-a[i])*t) for i in range(3)))
for y in range(B):
    grad.paste(strip.crop((y,0,y+B,1)),(0,y))
mask=Image.new("L",(B,B),0)
m=100*SS
ImageDraw.Draw(mask).rounded_rectangle((m,m,B-m,B-m),radius=185*SS,fill=255)
icon=Image.new("RGBA",(B,B),(0,0,0,0)); icon.paste(grad,(0,0),mask)
d=ImageDraw.Draw(icon)
cx,cy=B*0.40,B*0.5; h=250*SS
d.polygon([(cx-h*0.55,cy-h*0.62),(cx-h*0.55,cy+h*0.62),(cx+h*0.62,cy)],fill="white")
# dos arcos de "stream" a la derecha
w=34*SS
for r in (205*SS,295*SS):
    box=(cx-r+h*0.12,cy-r,cx+r+h*0.12,cy+r)
    d.arc(box,-40,40,fill="white",width=w)
icon=icon.resize((S,S),Image.LANCZOS)
icon.save(f"{out}/icon-1024.png")
icon.resize((256,256),Image.LANCZOS).save(f"{out}/icon-256.png")
icon.save(f"{out}/icon.ico",sizes=[(16,16),(32,32),(48,48),(64,64),(128,128),(256,256)])
