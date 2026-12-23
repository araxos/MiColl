"""Renders the Sakura logo: the MiColl M (outline from micoll-icon-sakura.svg) as a body
of pink glass, with a petal instead of the sparkle. The outline is inflated like a balloon,
then lit with a few soft boxes, refraction and light gathering at the far edge.

    pip install numpy scipy opencv-python pillow
    python scripts/make-sakura-logo.py src/assets/icons/micoll-logo-sakura-glass.png
"""
import re,sys,math,numpy as np,cv2
from scipy.sparse import coo_matrix
from scipy.sparse.linalg import spsolve
from scipy.ndimage import gaussian_filter as G, distance_transform_edt as DT, map_coordinates
from PIL import Image
S=768; K=S/256
s=open('src/assets/icons/micoll-icon-sakura.svg',encoding='utf8').read()
d=re.search(r'id="m" d="([^"]*)"',s).group(1)
n=np.array(re.findall(r'-?[\d.]+',d),float).reshape(-1,2)
P=[n[0]]
for i in range(1,len(n)-2,3):
    a=P[-1];b,c,e=n[i:i+3]
    for t in np.linspace(.2,1,5):P.append((1-t)**3*a+3*(1-t)**2*t*b+3*(1-t)*t*t*c+t**3*e)
def bez(p,q,r,z,m=30):
    t=np.linspace(0,1,m)[:,None];return (1-t)**3*p+3*(1-t)**2*t*q+3*(1-t)*t*t*r+t**3*z
A=lambda *x:np.array(x,float)
pet=np.vstack([bez(A(0,0),A(-.44,-.2),A(-.56,-.72),A(-.2,-1)),A(0,-.84),bez(A(.2,-1),A(.56,-.72),A(.44,-.2),A(0,0))])
def place(p,x,y,l,r,w=1):
    r=math.radians(r);p=p*[l*w,l];return np.c_[p[:,0]*math.cos(r)-p[:,1]*math.sin(r)+x,p[:,0]*math.sin(r)+p[:,1]*math.cos(r)+y]
def mask(polys):
    m=np.zeros((S*2,S*2),np.uint8)
    for p in polys: cv2.fillPoly(m,[np.round(np.array(p)*K*2*16).astype(np.int32)],255,cv2.LINE_AA,4)
    return cv2.resize(m,(S,S),interpolation=cv2.INTER_AREA)/255.
def inflate(m,q=2):
    b=cv2.resize(m,(S//q,S//q),interpolation=cv2.INTER_AREA)>.5
    idx=-np.ones(b.shape,int);ys,xs=np.nonzero(b);N=len(ys);idx[ys,xs]=np.arange(N)
    R=[np.arange(N)];C=[np.arange(N)];V=[np.full(N,4.)]
    for dy,dx in((0,1),(0,-1),(1,0),(-1,0)):
        j=idx[ys+dy,xs+dx];k=j>=0;R.append(np.nonzero(k)[0]);C.append(j[k]);V.append(np.full(k.sum(),-1.))
    u=spsolve(coo_matrix((np.concatenate(V),(np.concatenate(R),np.concatenate(C)))).tocsc(),np.ones(N))
    h=np.zeros(b.shape);h[ys,xs]=u;return cv2.resize(h,(S,S),interpolation=cv2.INTER_CUBIC).clip(0)*q*q
hexc=lambda h:np.array([int(h[i:i+2],16) for i in(1,3,5)])/255.
def ramp(t,st):
    t=np.clip(t,0,1);xs=[a for a,_ in st];cs=np.array([hexc(c) for _,c in st]);return np.stack([np.interp(t,xs,cs[:,i]) for i in range(3)],-1)
Mm=mask([P]);Pm=mask([place(pet,216,74,44,38,.9)])
yy,xx=np.mgrid[0:S,0:S]/S
ss=lambda a,b,x:(lambda t:t*t*(3-2*t))(np.clip((x-a)/(b-a),0,1))
def render(m):
    h2=inflate(m);mx=h2.max();R=30*K
    h=np.sqrt(h2/mx)*R; h=G(h,2.0)
    gy,gx=np.gradient(h);gx*=1.0;gy*=1.0
    nz=1/np.sqrt(1+gx*gx+gy*gy);nx=-gx*nz;ny=-gy*nz
    dist=DT(m>.5)/K
    fres=(1-nz)**2.2
    # reflection vector for view (0,0,1)
    rx=2*nz*nx;ry=2*nz*ny;rz=2*nz*nz-1
    base=np.stack([ramp((.62*(yy+ny*k)+.38*(xx+nx*k)-.22)/.62,[(0,'#ffcfe4'),(.3,'#ff9cc8'),(.62,'#f0529c'),(1,'#a81763')])[...,i] for i,k in enumerate((-.13,-.10,-.07))],-1)
    base*= (1-.42*np.exp(-dist/3.2))[...,None]          # dark refraction rim
    caus=np.exp(-((dist-9)/6)**2)*ss(-.1,.75,ny*.75+nx*.55)   # light gathers opposite the lamp
    base=base+caus[...,None]*np.array([.62,.42,.40])
    ed=.95;spec=1.
    # softboxes in the reflected room
    b1=ss(.35,.55,-ry)*(1-ss(.80,.92,-ry))*ss(-.75,-.6,rx)*(1-ss(.30,.5,rx))
    b2=ss(.62,.72,rx)*(1-ss(.84,.93,rx))*ss(-.35,-.15,-ry)*(1-ss(.45,.6,-ry))
    b3=ss(.55,.75,ry)*(1-ss(.86,.95,ry))*(1-ss(.2,.6,np.abs(rx)))
    c=base+spec*(b1[...,None]*np.array([.80,.78,.80])+b2[...,None]*np.array([.42,.36,.46])+b3[...,None]*np.array([.30,.16,.24]))
    c=c+(fres*ed*.45*ss(-.6,.8,-ny))[...,None]*np.array([1,.86,.94])
    lx=(rx*-.42+ry*-.62+rz*.66);c=c+(np.clip(lx,0,1)**60*spec*.8)[...,None]
    c=np.where(c>.82,.82+.18*np.tanh((c-.82)/.18),c).clip(0,1)
    return c
def comp():
    out=np.zeros((S,S,4))
    for m in(Mm,Pm):
        c=render(m);a=m[...,None]
        out[...,:3]=out[...,:3]*(1-a)+c*a;out[...,3:]=out[...,3:]+a*(1-out[...,3:])
    # straight alpha: bleed colour at edge
    rgb=out[...,:3]/np.maximum(out[...,3:],1e-3)
    return Image.fromarray((np.dstack([rgb.clip(0,1),out[...,3]])*255).round().astype(np.uint8),'RGBA')
if __name__=='__main__':
    comp().resize((256,256),Image.LANCZOS).save(sys.argv[1],optimize=True)
