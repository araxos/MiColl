"""Builds MiCollPetal, the title font of the Sakura theme.
Drawn from scratch, no other font is in it. Every letter is a handful of pen strokes
(glyphs), and a stroke swells in the middle and runs out thin like a blossom petal
(ribbon). The dots are little petals with a notch. Latin with the European accents,
everything else falls back to the theme font.

    pip install fonttools shapely brotli numpy
    python scripts/make-sakura-font.py src/assets/fonts/MiCollPetal.woff2

After a rebuild, bump the ?v= number in index.css so the app loads the new file.
"""
import math
import sys
import unicodedata

import numpy as np
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from shapely import affinity
from shapely.geometry import Polygon
from shapely.geometry.polygon import orient
from shapely.ops import unary_union

# W/T: thick and thin, lens: how much a stroke swells, tap/mn: how long and how thin its
# ends run out, gap: how far strokes stay off the stem, sx: width, sb: side bearing
STYLE = dict(sq=2.0, r=215, arch=350, R=335, W=84, T=24, pw=1.3, gap=-14, tap=190, mn=0.12,
             lens=0.72, ringgap=3, sx=0.86, sb=62, dot=105, space=250)
CHARS = [*range(0x21, 0x7F), *range(0xA1, 0x180), 0x218, 0x219, 0x21A, 0x21B, 0x2013, 0x2014,
         0x2018, 0x2019, 0x201C, 0x201D, 0x201E, 0x2026]

C=700;X=480;AS=730;DS=-200
def arc(cx,cy,rx,ry,a0,a1,sq=2.0):
    n=max(8,int(abs(a1-a0)/3));o=[]
    for i in range(n+1):
        a=math.radians(a0+(a1-a0)*i/n);c,s=math.cos(a),math.sin(a)
        k=lambda v:math.copysign(abs(v)**(2/sq),v);o.append((cx+rx*k(c),cy+ry*k(s)))
    return o
def ln(*p):
    o=[p[0]]
    for a,b in zip(p,p[1:]):
        n=max(2,int(math.dist(a,b)/12));o+=[(a[0]+(b[0]-a[0])*i/n,a[1]+(b[1]-a[1])*i/n) for i in range(1,n+1)]
    return o
def bz(*p,n=40):
    o=[p[0]]
    for i in range(1,len(p),3):
        a,b,c,d=o[-1],*p[i:i+3]
        o+=[tuple((1-t)**3*a[k]+3*(1-t)**2*t*b[k]+3*(1-t)*t*t*c[k]+t**3*d[k] for k in(0,1)) for t in np.linspace(1/n,1,n)]
    return o
# a stroke: path, start end, end end ("" cut, j joins a stem, p runs out in a point), weight factor
def glyphs(o):
    Q=o['sq'];J='j';p='p'
    st=lambda x,a=0,b=X:(ln((x,b),(x,a)),'','',1)
    bar=lambda y,a,b,s='',e='':(ln((a,y),(b,y)),s,e,1)
    r=o['r'];b=2*r;O=lambda cx,cy,rx,ry,a,z,s=p,e=p:(arc(cx,cy,rx,ry,a,z,Q),s,e,1)
    h=X/2;aw=o['arch'];ar=aw/2
    arch=lambda x:(arc(x+ar,X-ar*1.05,ar,ar*1.05,168,0,Q)+ln((x+aw,X-ar*1.05),(x+aw,0))[1:],J,'',1)
    G={}
    G['a']=[O(r,h,r,h,38,322),st(b)]
    G['b']=[st(0,0,AS),O(r,h,r,h,142,-142)]
    G['c']=[O(r,h,r,h,45,315)]
    G['d']=[O(r,h,r,h,38,322),st(b,0,AS)]
    G['e']=[O(r,h,r,h,2,316,J),(ln((36,h+4),(b-6,h+4)),J,J,1)]
    G['f']=[(ln((85,0),(85,AS-140))+arc(85+125,AS-140,125,140,180,62,Q)[1:],'',p,1),bar(X-15,0,215,p,p)]
    G['g']=[O(r,h,r,h,38,322),(ln((b,X),(b,-55))+arc(b-r*.95,-55,r*.95,-DS-55,0,-140,Q)[1:],'',p,1)]
    G['h']=[st(0,0,AS),arch(0)]
    G['i']=[st(0),('dot',0,X+150)]
    G['j']=[(ln((90,X),(90,-70))+arc(-20,-70,110,130,0,-95,Q)[1:],'',p,1),('dot',90,X+150)]
    G['k']=[st(0,0,AS),(bz((300,X),(210,360),(130,300),(16,248)),'',J,1),(bz((110,292),(190,230),(240,110),(330,0)),J,'',1)]
    G['l']=[st(0,0,AS)]
    G['m']=[st(0),arch(0),arch(aw)]
    G['n']=[st(0),arch(0)]
    G['o']=[('ring',r,h,r,h)]
    G['p']=[st(0,DS),O(r,h,r,h,142,-142)]
    G['q']=[O(r,h,r,h,38,322),st(b,DS)]
    G['r']=[st(0),(arc(150,X-140,150,140,168,62,Q),J,p,1)]
    G['s']=[(bz((285,385),(262,455),(212,X),(150,X),(75,X),(20,430),(20,362),(20,215),(300,275),(300,125),(300,45),(230,0),(150,0),(75,0),(20,35),(0,105)),p,p,1)]
    G['t']=[(ln((85,650),(85,130))+arc(195,130,110,130,180,285,Q)[1:],'',p,1),bar(X-15,0,215,p,p)]
    G['u']=[(ln((0,X),(0,ar*1.05))+arc(ar,ar*1.05,ar,ar*1.05,180,348,Q)[1:],'',J,1),st(aw)]
    V=lambda x,w,H:[(ln((x,H),(x+w/2,0)),'','',1.05),(ln((x+w,H),(x+w/2+8,30)),'',J,.0)]
    G['v']=V(0,370,X);G['w']=V(0,300,X)+V(290,300,X)
    G['x']=[(ln((0,X),(350,0)),'','',1.05),(ln((340,X),(195,262)),'',J,0),(ln((155,218),(10,0)),J,'',0)]
    G['y']=[(ln((0,X),(185,0)),'','',1.05),(bz((370,X),(300,300),(230,90),(170,-60),(140,-140),(90,DS),(10,DS)),'',p,0)]
    G['z']=[bar(X-13,10,330,p),(ln((325,X-20),(8,18)),J,J,1),bar(13,0,340,'',p)]
    G['ß']=[(ln((0,0),(0,AS-150))+arc(140,AS-150,140,150,180,0,Q)[1:]+bz((280,AS-150),(280,480),(130,470),(130,400),(130,300),(330,290),(330,140),(330,40),(250,0),(180,0),(140,0),(110,10),(90,30))[1:],'',p,1)]
    R=o['R'];c=C/2
    G['A']=[(ln((262,C-30),(0,0)),J,'',0),(ln((255,C),(530,0)),'','',1.05)]+[bar(215,150,400,p,p)]
    G['B']=[st(0,0,C),(ln((0,C-13),(150,C-13))+arc(150,C-13-155,155,155,90,-90,2)[1:]+ln((150,C-323),(70,C-323))[1:],J,p,1),(ln((110,C-323),(170,C-323))+arc(170,195,190,182,90,-90,2)[1:]+ln((170,13),(0,13))[1:],p,J,1)]
    G['C']=[O(R,c,R,c,48,312)]
    G['D']=[st(0,0,C),(ln((0,C-13),(150,C-13))+arc(150,c,R*1.55-60,c-13,90,-90,Q)[1:]+ln((150,13),(0,13))[1:],J,J,1)]
    G['E']=[st(0,0,C),bar(C-13,0,350,J,p),bar(c+5,0,300,J,p),bar(13,0,360,J,p)]
    G['F']=[st(0,0,C),bar(C-13,0,350,J,p),bar(c-5,0,295,J,p)]
    G['G']=[O(R,c,R,c,48,340,p,J),(ln((2*R*.55,c-40),(2*R-15,c-40),),p,'',1),(ln((2*R-15,c-60),(2*R-15,0)),J,'',1)]
    G['H']=[st(0,0,C),st(480,0,C),bar(c+5,0,480,J,J)]
    G['I']=[st(0,0,C)]
    G['J']=[(ln((250,C),(250,170))+arc(110,170,140,170,0,-140,Q)[1:],'',p,1)]
    G['K']=[st(0,0,C),(bz((400,C),(290,520),(170,430),(18,355)),'',J,0),(bz((150,425),(260,330),(330,150),(430,0)),J,'',1.05)]
    G['L']=[st(0,0,C),bar(13,0,340,J,p)]
    G['M']=[st(0,0,C),(ln((24,C),(300,130)),J,p,1.05),(ln((575,C),(322,130)),J,p,0),st(600,0,C)]
    G['N']=[st(0,0,C),(ln((14,C),(486,0)),J,J,1.05),st(500,0,C)]
    G['O']=[('ring',R,c,R,c)]
    G['P']=[st(0,0,C),(ln((0,C-13),(170,C-13))+arc(170,C-13-190,190,190,90,-90,2)[1:]+ln((170,C-393),(60,C-393))[1:],J,p,1)]
    G['Q']=[('ring',R,c,R,c),(bz((R+30,190),(R+90,150),(R+150,60),(R+260,-50)),p,'',1)]
    G['R']=[st(0,0,C),(ln((0,C-13),(165,C-13))+arc(165,C-13-180,185,180,90,-90,2)[1:]+ln((165,C-373),(60,C-373))[1:],J,p,1),(bz((190,C-385),(270,240),(320,110),(400,0)),J,'',1.05)]
    G['S']=[(bz((400,565),(370,655),(300,C),(215,C),(105,C),(30,625),(30,530),(30,310),(430,410),(430,185),(430,70),(330,0),(215,0),(105,0),(30,55),(0,150)),p,p,1)]
    G['T']=[bar(C-13,0,480,p,p),(ln((240,C-20),(240,0)),J,'',1)]
    G['U']=[(ln((0,C),(0,230))+arc(230,230,230,230,180,360,Q)[1:]+ln((460,230),(460,C))[1:],'','',1)]
    G['V']=V(0,530,C);G['W']=V(0,430,C)+V(415,430,C)
    G['X']=[(ln((0,C),(490,0)),'','',1.05),(ln((475,C),(268,382)),'',J,0),(ln((222,318),(15,0)),J,'',0)]
    G['Y']=[(ln((0,C),(245,320),),'','',1.05),(ln((490,C),(262,345)),'',J,0),(ln((245,330),(245,0)),'','',1)]
    G['Z']=[bar(C-13,15,460,p),(ln((450,C-20),(10,20)),J,J,1),bar(13,0,475,'',p)]
    G['0']=[('ring',205,c,205,c)]
    G['1']=[(ln((150,C),(150,0)),'','',1),(bz((140,C-14),(100,610),(60,575),(0,550)),J,p,0)]
    G['2']=[(bz((10,540),(30,650),(110,C),(195,C),(300,C),(375,630),(375,525),(375,360),(180,230),(12,18)),p,J,1),bar(13,0,390,'',p)]
    G['3']=[(bz((15,580),(45,660),(110,C),(185,C),(290,C),(350,635),(350,540),(350,440),(270,378),(130,372)),p,p,1),(bz((190,372),(310,366),(385,300),(385,190),(385,70),(300,0),(185,0),(95,0),(25,45),(0,130)),p,p,1)]
    G['4']=[(ln((310,C),(8,190)),'',J,0),bar(175,0,430,'',p),(ln((325,430),(325,0)),p,'',1)]
    G['5']=[bar(C-13,60,360,J,p),(ln((58,C),(35,390)),'',J,1),(bz((40,375),(80,425),(130,440),(185,440),(310,440),(385,350),(385,225),(385,90),(300,0),(180,0),(90,0),(25,45),(0,125)),p,p,1)]
    G['6']=[(bz((345,C),(170,600),(0,440),(0,225),(0,90),(85,0),(200,0),(315,0),(400,90),(400,215),(400,340),(320,430),(210,430),(120,430),(50,380),(22,300)),p,p,1)]
    G['7']=[bar(C-13,0,390,'',p),(bz((385,C-20),(290,470),(180,250),(140,0)),J,'',1)]
    G['8']=[('ring',190,C-168,155,168),('ring',190,182,190,182)]
    G['9']=[(lambda q:([(400-x,C-y) for x,y in q[0][0]],*q[0][1:]))(G['6'])]
    G['(']=[(arc(230,c-30,230,470,125,235),p,p,1)];G[')']=[(arc(0,c-30,230,470,55,-55),p,p,1)]
    G['/']=[(ln((250,C+20),(0,-70)),'','',.4)];G['-']=[bar(X/2,0,210,p,p)];G['–']=[bar(X/2,0,330,p,p)];G['—']=[bar(X/2,0,520,p,p)]
    G['+']=[bar(280,0,320,p,p),(ln((160,440),(160,120)),p,p,1)];G['.']=[('dot',0,38)];G['·']=[('dot',0,X/2)];G[':']=[('dot',0,38),('dot',0,X-70)];G['…']=[('dot',i*170,38) for i in range(3)]
    G[',']=[(bz((40,70),(45,10),(25,-50),(-15,-95)),'',p,1)];G["'"]=G['’']=[(bz((30,C),(35,640),(20,590),(-5,550)),'',p,1)]
    G['!']=[(ln((0,C),(0,190)),'',p,1),('dot',0,38)]
    G['?']=[(bz((0,560),(25,655),(90,C),(165,C),(260,C),(325,635),(325,545),(325,400),(165,400),(165,195)),p,p,1),('dot',165,38)]
    G['&']=[(bz((440,0),(330,130),(85,440),(85,570),(85,650),(130,C),(195,C),(260,C),(300,655),(300,590),(300,450),(0,400),(0,185),(0,70),(80,0),(185,0),(320,0),(400,130),(420,300)),'',p,1)]
    G['„']=[(bz((40+k,70),(45+k,10),(25+k,-50),(-15+k,-95)),'',p,1) for k in(0,110)];G['”']=[(bz((30+k,C),(35+k,640),(20+k,590),(-5+k,550)),'',p,1) for k in(0,110)]
    G['‘']=[(bz((5,550),(0,610),(15,660),(40,C)),'',p,1)];G['“']=[(bz((5+k,550),(0+k,610),(15+k,660),(40+k,C)),'',p,1) for k in(0,110)]
    G['ł']=G['l']+[(ln((-95,300),(95,420)),p,p,.6)];G['Ł']=G['L']+[(ln((-90,290),(170,440)),p,p,.6)]
    G['ı']=[st(0)]
    G['_']=[bar(-60,0,400)]
    return G


def petal(cx,cy,h,rot=0):
    pts=[]
    def bz(p,q,r,z):
        for t in np.linspace(0,1,14):pts.append(tuple((1-t)**3*np.array(p)+3*(1-t)**2*t*np.array(q)+3*(1-t)*t*t*np.array(r)+t**3*np.array(z)))
    bz((0,-.5),(-.5,-.28),(-.66,.26),(-.24,.5));pts.append((0,.3));bz((.24,.5),(.66,.26),(.5,-.28),(0,-.5))
    return affinity.translate(affinity.rotate(affinity.scale(Polygon(pts),h,h,origin=(0,0)),rot,origin=(0,0)),cx,cy)


def ribbon(pts,s,e,k,o):
    W,T=o['W'],o['T']
    q=[pts[0]]
    for z in pts[1:]:
        if math.dist(z,q[-1])>1.5:q.append(z)
    q=np.array(q);seg=np.hypot(*np.diff(q,axis=0).T);L=np.r_[0,np.cumsum(seg)];tot=L[-1]
    a=o['gap']+W*.5 if s=='j' else 0;b=o['gap']+W*.5 if e=='j' else 0
    n=max(10,int((tot-a-b)/5));t=np.linspace(a,tot-b,n);P=np.c_[np.interp(t,L,q[:,0]),np.interp(t,L,q[:,1])]
    d=np.gradient(P,axis=0);d/=np.hypot(*d.T)[:,None]+1e-9
    v=np.abs(d[:,1])**o['pw'];w=T+(W-T)*v
    if k!=1:w=T*1.25+(w-T*1.25)*k if k<1 else w*k
    l=t-t[0];m=t[-1]-t
    def tap(x,E,mn):
        z=np.clip(x/E,0,1);return mn+(1-mn)*np.sin(z*math.pi/2)
    ts=o['tap']
    if s:w=w*tap(l,min(ts,l[-1]*.6),o['mn'])
    if e:w=w*tap(m,min(ts,l[-1]*.6),o['mn'])
    if o['lens'] and l[-1]>150:
        u=l/l[-1];w=w*(1-o['lens']+o['lens']*np.sin(math.pi*np.clip(u*.86+.07,0,1))**.8*1.25)
    N=np.c_[-d[:,1],d[:,0]]*(w/2)[:,None];A,B=P+N,P-N
    qs=[Polygon([A[i],B[i],B[i+1],A[i+1]]).convex_hull for i in range(n-1)]
    r=unary_union([z.buffer(.3) for z in qs if z.area>0])
    return r
def ring(cx,cy,rx,ry,o):
    # two halves that almost meet, like a closed bud
    g=o['ringgap']
    if g:return unary_union([ribbon(arc(cx,cy,rx,ry,62+g,242-g,o['sq']),'p','p',1,o),ribbon(arc(cx,cy,rx,ry,242+g,422-g,o['sq']),'p','p',1,o)])
    return unary_union([ribbon(arc(cx,cy,rx,ry,0,190,o['sq']),'','',1,{**o,'lens':0}),ribbon(arc(cx,cy,rx,ry,180,370,o['sq']),'','',1,{**o,'lens':0})])


def marks(o):
    p = 'p'
    acute = [(bz((0,0),(20,30),(45,70),(75,110)),p,'',1)]
    comma = [(bz((40,-60),(45,-100),(30,-140),(0,-175)),'',p,1)]
    return {
        '\u0301': acute,
        '\u0300': [(bz((75,0),(55,30),(30,70),(0,110)),p,'',1)],
        '\u0302': [(ln((0,0),(75,95)),p,'',.4),(ln((75,95),(150,0)),'',p,.4)],
        '\u030c': [(ln((0,95),(75,0)),p,'',.4),(ln((75,0),(150,95)),'',p,.4)],
        '\u0303': [(bz((0,20),(40,95),(80,70),(100,45),(120,20),(160,0),(200,75)),p,p,1)],
        '\u0304': [(ln((0,40),(190,40)),p,p,1)],
        '\u0306': [(bz((0,90),(20,0),(140,0),(160,90)),p,p,1)],
        '\u030b': [(bz((k,0),(20+k,30),(45+k,70),(75+k,110)),p,'',1) for k in (0,110)],
        '\u0327': [(bz((60,-10),(20,-60),(110,-80),(70,-140),(50,-165),(20,-165),(0,-150)),'',p,1)],
        '\u0326': comma,
        '\u0328': [(bz((60,5),(10,-50),(-10,-150),(90,-150)),'',p,1)],
    }


def shapes(o):
    """Every glyph as (shape, advance width)."""
    drawn = {}
    for ch, strokes in glyphs(o).items():
        parts = []
        for q in strokes:
            if q[0] == 'dot': parts.append(petal(q[1], q[2], o['dot'], -28))
            elif q[0] == 'ring': parts.append(ring(*q[1:], o))
            else: parts.append(ribbon(*q, o))
        drawn[ch] = affinity.scale(unary_union(parts), o['sx'], 1, origin=(0, 0))
    # round and open sides sit closer than stems
    left_round, left_open = set('cedgoqaCGOQ0689'), set('vwxyAVWXYTfjtJ/łŁ')
    right_round, right_open = set('bopODQ089eP)'), set('vwxyAVWXYTfrktzKLRcCEFLsZ/łŁ')
    sb = o['sb']
    def bearings(ch):
        return (sb * (.72 if ch in left_round else .35 if ch in left_open else 1),
                sb * (.72 if ch in right_round else .3 if ch in right_open else 1))
    out, mk = {}, marks(o)
    for ch in map(chr, CHARS):
        if ch in drawn:
            l, r = bearings(ch)
            b = drawn[ch].bounds
            out[ch] = (affinity.translate(drawn[ch], l - b[0], 0), b[2] - b[0] + l + r)
            continue
        d = unicodedata.normalize('NFD', ch)
        if len(d) != 2 or d[0] not in drawn or d[1] not in mk and d[1] not in '\u0308\u0307\u030a':
            continue
        base = drawn['ı' if d[0] == 'i' and d[1] != '\u0328' else d[0]]
        b = base.bounds
        cx, top = (b[0] + b[2]) / 2, (C if d[0].isupper() or d[0] in 'l' else X) + 70
        if d[1] == '\u0308':
            m = unary_union([petal(cx + k, top + 45, o['dot'] * .85, -28) for k in (-75, 75)])
        elif d[1] == '\u0307':
            m = petal(cx, top + 45, o['dot'], -28)
        elif d[1] == '\u030a':
            m = ring(cx, top + 40, 48, 48, {**o, 'W': o['T'] * 1.3, 'ringgap': 0})
        else:
            m = unary_union([ribbon(*q, o) for q in mk[d[1]]])
            k = m.bounds
            below = d[1] in '\u0326\u0327\u0328'
            x = b[2] - (k[2] - k[0]) * .75 - k[0] if d[1] == '\u0328' else cx - (k[0] + k[2]) / 2
            if d[1] == '\u030c' and d[0] in 'dtl':  # beside the tall stem, as in ď ť ľ
                m = unary_union([ribbon(*q, o) for q in mk['\u0326']])
                m = affinity.translate(m, b[2] + 18, C + 60)
            else:
                m = affinity.translate(m, x, 0 if below else top - k[1])
        l, r = bearings(d[0])
        s = unary_union([base, m])
        wide = max(0, s.bounds[2] - b[2]) if d[1] == '\u030c' and d[0] in 'dtl' else 0
        out[ch] = (affinity.translate(s, l - b[0], 0), b[2] - b[0] + l + r + wide)
    return out


def outline(shape):
    pen = TTGlyphPen(None)
    for p in [shape] if shape.geom_type == 'Polygon' else shape.geoms:
        p = p.buffer(1).buffer(-1).simplify(.35)
        if p.geom_type != 'Polygon' or p.area < 30:
            continue
        p = orient(p, -1)
        for ring_ in [p.exterior, *p.interiors]:
            pts = [(round(x), round(y)) for x, y in ring_.coords[:-1]]
            if len(pts) > 2:
                pen.moveTo(pts[0])
                for q in pts[1:]:
                    pen.lineTo(q)
                pen.closePath()
    return pen.glyph()


def main(target):
    done = shapes(STYLE)
    names = {ord(ch): f'uni{ord(ch):04X}' for ch in done}
    fb = FontBuilder(1000, isTTF=True)
    fb.setupGlyphOrder(['.notdef', 'space', *names.values()])
    fb.setupCharacterMap({0x20: 'space', 0xA0: 'space', **names})
    glyf = {'.notdef': TTGlyphPen(None).glyph(), 'space': TTGlyphPen(None).glyph()}
    glyf.update({names[ord(ch)]: outline(s) for ch, (s, _) in done.items()})
    fb.setupGlyf(glyf)
    widths = {'.notdef': 500, 'space': STYLE['space'], **{names[ord(ch)]: round(w) for ch, (_, w) in done.items()}}
    fb.setupHorizontalMetrics({n: (w, getattr(fb.font['glyf'][n], 'xMin', 0)) for n, w in widths.items()})
    # same line box as the theme font has room for, so titles keep their height
    fb.setupHorizontalHeader(ascent=930, descent=-250)
    fb.setupNameTable({'familyName': 'MiColl Petal', 'styleName': 'Regular', 'copyright': 'MiColl'})
    fb.setupOS2(sTypoAscender=930, sTypoDescender=-250, sTypoLineGap=0, usWinAscent=930, usWinDescent=250,
                sxHeight=X, sCapHeight=C)
    fb.setupPost()
    fb.font.flavor = 'woff2'
    fb.save(target)
    print(len(done), 'glyphs')


if __name__ == '__main__':
    main(sys.argv[1])
