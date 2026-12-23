"""Makes the scan-*.pdf files the viewer is tested with (needs Pillow and the program jbig2).
Run:  python3 tests/files/make_scans.py <folder>"""
# Scanned pages as real scanners write them: a soft picture behind, the words as black-and-white masks above
import io
import os
import subprocess
import sys

from PIL import Image, ImageDraw, ImageFont
out=sys.argv[1]; os.makedirs(out,exist_ok=True); os.chdir(out)
W,H=1240,877
f=ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",44)
def words(t):
    im=Image.new("1",(W,H),1); d=ImageDraw.Draw(im)
    for i in range(6): d.text((90,120+i*110),f"{t} line {i+1}",font=f,fill=0)
    return im
def pdf(name,objs):
    b=b"%PDF-1.7\n"; at=[]
    for i,o in enumerate(objs): at.append(len(b)); b+=b"%d 0 obj\n"%(i+1)+o+b"\nendobj\n"
    x=len(b); b+=b"xref\n0 %d\n0000000000 65535 f \n"%(len(objs)+1)+b"".join(b"%010d 00000 n \n"%a for a in at)+b"trailer<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF"%(len(objs)+1,x)
    open(name,"wb").write(b)
def st(d,data): return b"<<"+d+b"/Length %d>>\nstream\n"%len(data)+data+b"\nendstream"
bg=Image.new("RGB",(W//4,H//4),(244,240,228)); b=io.BytesIO(); bg.save(b,"JPEG"); BG=st(b"/Type/XObject/Subtype/Image/Width %d/Height %d/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/DCTDecode"%bg.size,b.getvalue())
def page(name,mask,extra=[]):
    c=b"q 842 0 0 595 0 0 cm /B Do Q q 0.05 0.1 0.45 rg 842 0 0 595 0 0 cm /M Do Q"
    pdf(name,[b"<</Type/Catalog/Pages 2 0 R>>",b"<</Type/Pages/Kids[3 0 R]/Count 1>>",b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 842 595]/Resources<</XObject<</B 4 0 R/M 5 0 R>>>>/Contents 6 0 R>>",BG,mask,st(b"",c)]+extra)
M=b"/Type/XObject/Subtype/Image/ImageMask true/Width %d/Height %d/BitsPerComponent 1"%(W,H)
im=words("JBIG2"); im.save("j.png")
page("scan-jbig2.pdf",st(M+b"/Filter/JBIG2Decode",subprocess.run(["jbig2","-p","j.png"],capture_output=True,check=True).stdout))
subprocess.run(["jbig2","-s","-p","j.png"],check=True,capture_output=True)
page("scan-jbig2-symbols.pdf",st(M+b"/Filter/JBIG2Decode/DecodeParms<</JBIG2Globals 7 0 R>>",open("output.0000","rb").read()),[st(b"",open("output.sym","rb").read())])
im=words("Fax"); im.save("f.tif",compression="group4",strip_size=10**7); t=Image.open("f.tif"); off,n=t.tag_v2[273],t.tag_v2[279]; raw=open("f.tif","rb").read(); assert len(off)==1,off
page("scan-fax.pdf",st(M+b"/Filter/CCITTFaxDecode/DecodeParms<</K -1/Columns %d/Rows %d/BlackIs1 %s>>"%(W,H,b"true"),raw[off[0]:off[0]+n[0]]))
jp=words("JPEG 2000").convert("RGB"); b=io.BytesIO(); jp.save(b,"JPEG2000",quality_mode="rates",quality_layers=[80])
c=b"q 842 0 0 595 0 0 cm /M Do Q"
pdf("scan-jpeg2000.pdf",[b"<</Type/Catalog/Pages 2 0 R>>",b"<</Type/Pages/Kids[3 0 R]/Count 1>>",b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 842 595]/Resources<</XObject<</M 4 0 R>>>>/Contents 5 0 R>>",st(b"/Type/XObject/Subtype/Image/Width %d/Height %d/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/JPXDecode"%(W,H),b.getvalue()),st(b"",c)])
# words in Japanese with a font that is not in the file, and symbols: these need PDF.js's own tables
t=b"BT /F1 30 Tf 60 480 Td <82b182f182c982bf82cd> Tj ET BT /F2 30 Tf 60 400 Td (abg) Tj ET BT /F3 30 Tf 60 320 Td (Plain words) Tj ET"
pdf("no-fonts-inside.pdf",[b"<</Type/Catalog/Pages 2 0 R>>",b"<</Type/Pages/Kids[3 0 R]/Count 1>>",b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 842 595]/Resources<</Font<</F1 5 0 R/F2 7 0 R/F3 8 0 R>>>>/Contents 4 0 R>>",st(b"",t),b"<</Type/Font/Subtype/Type0/BaseFont/MS-Mincho/Encoding/90ms-RKSJ-H/DescendantFonts[6 0 R]>>",b"<</Type/Font/Subtype/CIDFontType2/BaseFont/MS-Mincho/CIDSystemInfo<</Registry(Adobe)/Ordering(Japan1)/Supplement 2>>/DW 1000/FontDescriptor 9 0 R>>",b"<</Type/Font/Subtype/Type1/BaseFont/Symbol>>",b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",b"<</Type/FontDescriptor/FontName/MS-Mincho/Flags 4/FontBBox[0 -136 1000 859]/ItalicAngle 0/Ascent 859/Descent -140/CapHeight 709/StemV 80>>"])
for n in ("j.png","f.tif","output.0000","output.sym"): os.remove(n)
