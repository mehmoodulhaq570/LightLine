import bpy, math, sys, time
import os; HERE=os.path.dirname(os.path.abspath(__file__))
from mathutils import Vector
out,W,H,samples=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]),int(sys.argv[4]); os.makedirs(out,exist_ok=True)
lo,hi,step=map(int,sys.argv[5].split(':')); FPS=int(sys.argv[6])
bpy.ops.wm.read_factory_settings(use_empty=True)
s=bpy.context.scene; R=math.radians
def mat(name):
    m=bpy.data.materials.new(name); m.use_nodes=True; t=m.node_tree
    return m,t,next(n for n in t.nodes if n.type=='BSDF_PRINCIPLED')
def aim(o,to): o.rotation_euler=(Vector(to)-o.location).to_track_quat('-Z','Y').to_euler()

# The logo's bolt with its corners rounded, traced from icon.png.
P=[Vector(((x-95.5)/50,(95-y)/50)) for x,y in [(133,23),(101,84),(143,84),(58,167),(91,104),(47,108),(75,65)]]
line=[]; rad=.07
for i,p in enumerate(P):
    a=(P[i-1]-p).normalized(); b=(P[(i+1)%len(P)]-p).normalized(); half=a.angle(b)/2
    cut=rad/math.tan(half); c=p+(a+b).normalized()*rad/math.sin(half); s0=p+a*cut-c; s1=p+b*cut-c; ang=s0.angle_signed(s1)
    for k in range(13):
        v=s0.copy(); v.rotate(__import__('mathutils').Matrix.Rotation(-ang*k/12,2)); line.append(c+v)
cu=bpy.data.curves.new('bolt','CURVE'); cu.dimensions='2D'; cu.fill_mode='BOTH'; cu.extrude=.17; cu.bevel_depth=.065; cu.offset=-.065; cu.bevel_resolution=10
sp=cu.splines.new('POLY'); sp.points.add(len(line)-1); sp.use_cyclic_u=True
for q,v in zip(sp.points,line): q.co=(v.x,v.y,0,1)
bolt=bpy.data.objects.new('bolt',cu); s.collection.objects.link(bolt); bolt.rotation_euler=(R(90),R(-3),R(24)); bolt.location=(0,0,.12)
m,t,b=mat('bolt'); n,l=t.nodes,t.links
tc=n.new('ShaderNodeTexCoord'); xyz=n.new('ShaderNodeSeparateXYZ'); l.new(tc.outputs['Object'],xyz.inputs[0])
mr=n.new('ShaderNodeMapRange'); mr.inputs[1].default_value=-.85; mr.inputs[2].default_value=.85; l.new(xyz.outputs[0],mr.inputs[0])
ramp=n.new('ShaderNodeValToRGB'); l.new(mr.outputs[0],ramp.inputs[0]); e=ramp.color_ramp.elements
e[0].color=(.80,.06,.95,1); e[1].color=(.01,.55,1,1); k=e.new(.45); k.color=(.20,.13,1,1)
ab=n.new('ShaderNodeMath'); ab.operation='ABSOLUTE'; l.new(xyz.outputs[1],ab.inputs[0])
tip=n.new('ShaderNodeMapRange'); tip.inputs[1].default_value=.75; tip.inputs[2].default_value=1.55; tip.inputs[4].default_value=.6; l.new(ab.outputs[0],tip.inputs[0])
mx=n.new('ShaderNodeMix'); mx.data_type='RGBA'; l.new(tip.outputs[0],mx.inputs[0]); l.new(ramp.outputs[0],mx.inputs[6]); mx.inputs[7].default_value=(.75,.78,1,1)
l.new(mx.outputs[2],b.inputs['Base Color']); l.new(mx.outputs[2],b.inputs['Emission Color'])
b.inputs['Emission Strength'].default_value=.32; b.inputs['Roughness'].default_value=.22; b.inputs['Coat Weight'].default_value=1; b.inputs['Coat Roughness'].default_value=.04
cu.materials.append(m)

# The editor behind it, from the website's screenshot.
from PIL import Image as Pic, ImageDraw
PICTURE=Pic.open(HERE+'/editor.png').convert('RGB').crop((0,0,2000,1356))
# The editor while it fills in: 'frame' is how bright the panels are, 'rows' how many code lines are written.
def screen(frame,rows,name):
    dark=Pic.new('RGB',PICTURE.size,(5,9,22)); p=Pic.blend(dark,PICTURE,frame)
    d=ImageDraw.Draw(p); d.rectangle((676,194,1974,1352),fill=tuple(int(a+(b-a)*frame) for a,b in zip((5,9,22),PICTURE.getpixel((1600,1280)))))
    for i in range(24):
        y=194+i*36; k=min(max(rows-i,0),1)
        if k<=0: break
        x=676+int(k*(1000 if k<1 else 1298)); p.paste(PICTURE.crop((676,y,x,y+36)),(676,y))
        if k<1: d.rectangle((x,y+2,x+17,y+33),fill=(225,225,255))
    path=f'{out}/{name}.png'; p.save(path); return path
def rounded(w,h,r):
    v=[]
    for q,(x,y) in enumerate([(-1,-1),(1,-1),(1,1),(-1,1)]):
        for i in range(9):
            a=(q+2+i/8)*math.pi/2; v.append((x*(w/2-r)+r*math.cos(a),y*(h/2-r)+r*math.sin(a),0))
    return v
sw,sh=6.0,6.0*.678; v=rounded(sw,sh,.09)
hub=bpy.data.objects.new('hub',None); s.collection.objects.link(hub)
me=bpy.data.meshes.new('win'); me.from_pydata(v,[],[list(range(len(v)))]); uv=me.uv_layers.new()
for lp in me.loops: x,y,_=v[lp.vertex_index]; uv.data[lp.index].uv=(x/sw+.5,y/sh+.5)
win=bpy.data.objects.new('win',me); s.collection.objects.link(win); win.parent=hub
so=win.modifiers.new('t','SOLIDIFY'); so.thickness=.07; so.offset=-1
m,t,b=mat('screen'); im=t.nodes.new('ShaderNodeTexImage'); t.links.new(im.outputs[0],b.inputs['Emission Color']); b.inputs['Emission Strength'].default_value=1.5
b.inputs['Base Color'].default_value=(.004,.008,.025,1); b.inputs['Roughness'].default_value=.3; b.inputs['Specular IOR Level'].default_value=.08; me.materials.append(m)
def light(name,col,power):
    m,t,b=mat(name); b.inputs['Base Color'].default_value=(0,0,0,1); b.inputs['Emission Color'].default_value=col; b.inputs['Emission Strength'].default_value=power; return m
neon=light('neon',(.3,.2,1,1),7); neon2=light('neon2',(.3,.2,1,1),5); hot=light('hot',(.8,.8,1,1),14)
# A tube of light along some points, drawn only between two parts of its length.
def tube(pts,r,material,parent=None,closed=False):
    c=bpy.data.curves.new('line','CURVE'); c.dimensions='3D'; c.bevel_depth=r; c.bevel_resolution=4; c.use_fill_caps=True; c.bevel_factor_mapping_start=c.bevel_factor_mapping_end='SPLINE'
    pts=list(pts)+([pts[0]] if closed else []); q=c.splines.new('POLY'); q.points.add(len(pts)-1)
    for a,p in zip(q.points,pts): a.co=(*p,1)
    c.materials.append(material); o=bpy.data.objects.new('line',c); s.collection.objects.link(o); o.parent=parent; return o
dense=[]
for a,b_ in zip(v,v[1:]+v[:1]):
    a,b_=Vector(a),Vector(b_); n_=max(1,int((b_-a).length/.05)); dense+=[a.lerp(b_,i/n_) for i in range(n_)]
k0=min(range(len(dense)),key=lambda i:(dense[i]-Vector((-sw/2+.09,-sh/2,0))).length); dense=dense[k0:]+dense[:k0]
frame=tube([(p.x,p.y,.02) for p in dense],.012,neon,hub,True)
bpy.ops.mesh.primitive_uv_sphere_add(radius=.034,segments=24,ring_count=12); head=bpy.context.object; head.data.materials.append(hot)
fl=bpy.data.lights.new('spark','POINT'); fl.color=(.5,.42,1); fl.shadow_soft_size=.15; spark=bpy.data.objects.new('spark',fl); s.collection.objects.link(spark); spark.visible_glossy=False
line=line[6:]+line[:6]
outline=tube([(p.x,p.y,0) for p in line],.016,neon2,None,True)
def swirl(a,b_):
    a,b_=Vector(a),Vector(b_); return [a.lerp(b_,t)+Vector((0,-1.5*math.sin(t*math.pi),.42*math.sin(t*math.pi))) for t in [i/60 for i in range(61)]]
stream=tube(swirl((1.55,2.6,2.3),(3.55,1.1,1.62)),.014,neon2)
tx=bpy.data.curves.new('name','FONT'); tx.body='LightLine'; tx.font=bpy.data.fonts.load(HERE+'/inter-800.ttf'); tx.offset=-.006; tx.size=.74; tx.align_x='CENTER'; tx.extrude=.03; tx.bevel_depth=.006; tx.space_character=1.03
word=bpy.data.objects.new('name',tx); s.collection.objects.link(word); word.visible_glossy=False; word.visible_diffuse=False; tx.materials.append(light('white',(.93,.9,1,1),.9)); word.rotation_euler=(R(90),0,R(-6))
bpy.ops.mesh.primitive_plane_add(size=80,location=(0,0,-1.4)); m,t,b=mat('floor'); b.inputs['Base Color'].default_value=(.34,.33,.46,1); b.inputs['Metallic'].default_value=1; b.inputs['Roughness'].default_value=.13; bpy.context.object.data.materials.append(m)
only=bpy.data.collections.new('bolt only'); only.objects.link(bolt)
def area(loc,to,w,h,en,col):
    d=bpy.data.lights.new('a','AREA'); d.shape='RECTANGLE'; d.size=w; d.size_y=h; d.energy=en; d.color=col
    a=bpy.data.objects.new('a',d); a.location=loc; aim(a,to); s.collection.objects.link(a); globals().setdefault('lamps',[]).append(a)
    if loc[1]<2: a.light_linking.receiver_collection=only
area((-3.2,-3.6,4.2),(0,0,.2),2.6,2.6,260,(1,.94,1))     # key
area((4.2,-1.2,1.2),(0,0,.1),.7,4,190,(.15,.65,1))        # blue edge
area((-4,1.2,1),(0,0,0),.7,4,240,(.85,.15,1))             # pink edge
area((0,6.5,-.9),(0,9,1.5),9,1,420,(.28,.16,1))           # glow on the back wall
bpy.ops.mesh.primitive_plane_add(size=80,location=(0,11,0),rotation=(R(90),0,0)); m,t,b=mat('wall'); b.inputs['Base Color'].default_value=(.05,.045,.12,1); b.inputs['Roughness'].default_value=.9; bpy.context.object.data.materials.append(m)
w=bpy.data.worlds.new('w'); s.world=w; w.use_nodes=True; next(x for x in w.node_tree.nodes if x.type=='BACKGROUND').inputs[0].default_value=(.004,.004,.012,1)
cam=bpy.data.objects.new('cam',bpy.data.cameras.new('cam')); s.collection.objects.link(cam); cam.location=(-.5,-11.7,.8); cam.data.lens=50; aim(cam,(0.08,0,.17)); s.camera=cam
cam.data.dof.use_dof=True; cam.data.dof.focus_distance=11.55; cam.data.dof.aperture_fstop=.55
r=s.render; r.engine='CYCLES'; s.cycles.samples=samples; s.cycles.use_denoising=True; s.cycles.use_adaptive_sampling=True; s.cycles.max_bounces=6
r.resolution_x,r.resolution_y=W,H; r.filepath=out; s.view_settings.view_transform='Standard'

s.cycles.max_bounces=4

import os
from bisect import bisect
from mathutils import Matrix
def along(o): # a tube's points and how far along each one is
    p=[Vector(q.co[:3]) for q in o.data.splines[0].points]; d=[0]
    for a,b_ in zip(p,p[1:]): d.append(d[-1]+(b_-a).length)
    return p,[x/d[-1] for x in d],d[-1]
def tip(path,k):
    p,d,_=path; i=min(max(bisect(d,k),1),len(p)-1); return p[i-1].lerp(p[i],(k-d[i-1])/max(d[i]-d[i-1],1e-9))
clamp=lambda v:max(0.,min(1.,v)); part=lambda t,a,b:clamp((t-a)/(b-a)); smooth=lambda t:t*t*(3-2*t); out3=lambda t:1-(1-t)**3; mix=lambda a,b,t:a+(b-a)*t
def level(mat_,v): next(n for n in mat_.node_tree.nodes if n.type=='BSDF_PRINCIPLED').inputs['Emission Strength'].default_value=v
hub.location=(-1.15,3,.72); hub.rotation_euler=(R(90),0,R(9))
turned=Matrix.Rotation(R(14),4,'Z')@Matrix.Rotation(R(-3),4,'Y')@Matrix.Rotation(R(90),4,'X')
DRAWN=Matrix.Translation((3.5,1.1,.42))@turned@Matrix.Scale(.9,4)
outline.matrix_world=DRAWN; bpy.context.view_layer.update(); HUB=hub.matrix_world.copy()
# The light leaves the window's top right corner and lands on the bolt's tip.
a_,b_=HUB@Vector((sw/2-.03,sh/2-.03,.02)),DRAWN@Vector((line[0].x,line[0].y,0))
for q,p in zip(stream.data.splines[0].points,swirl(a_,b_)): q.co=(*p,1)
round_,flight,drawing=along(frame),along(stream),along(outline); bottom=(sw-.18)/round_[2]
# The camera's stops: time, x, distance, height, what it looks at (x, z). Averaged over a while, so it never jerks.
STOPS=[(0,-3.3,8.3,-.6,-1.3,-.6),(.7,-3.2,8.7,-.5,-1.2,-.5),(1.7,-2.6,10.4,.1,-1,.5),(2.9,-2.1,9.7,.5,-.9,.62),(4,-.4,12.2,.7,.6,.5),(4.8,.2,12.35,.75,.66,.4),(5.5,.5,12.5,.8,.66,.36)]
def stop(t):
    for a,b in zip(STOPS,STOPS[1:]):
        if t<b[0]: k=part(t,a[0],b[0]); return [mix(x,y,k) for x,y in zip(a[1:],b[1:])]
    return STOPS[-1][1:]
def camera(t): v=[stop(t+(i-12)*.55/12) for i in range(25)]; w=[1-abs(i-12)/13 for i in range(25)]; return [sum(x[j]*k for x,k in zip(v,w))/sum(w) for j in range(5)]
glowlamp=lamps[-1]; FLASH=4.5; white=tx.materials[0]
for f in range(lo,hi+1,step):
    path=f'{out}/{f:04d}.png'
    if os.path.exists(path): continue
    t=(f-1)/FPS
    # The line: along the floor, then round the window.
    k=bottom*smooth(part(t,.2,.95))+(1-bottom)*smooth(part(t,1.05,2.0))
    frame.hide_render=k<=0; frame.data.bevel_factor_end=max(k,.0001)
    level(neon,mix(4.5,1.5,smooth(part(t,2.05,2.9)))+4*math.exp(-abs(t-2.0)*9)-.6*part(t,3.6,4.4))
    # The editor fills in, and the code is written line by line.
    fill=smooth(part(t,1.95,2.5)); rows=24*part(t,2.3,3.5); win.hide_render=t<1.9
    old=im.image; im.image=bpy.data.images.load(screen(fill,rows,'_screen')); im.image.reload()
    if old and old!=im.image: bpy.data.images.remove(old)
    # The light flies out and draws the bolt.
    go,leave=smooth(part(t,3.45,3.9)),smooth(part(t,3.65,4.05)); ink=smooth(part(t,3.88,FLASH-.02))
    stream.hide_render=go<=leave; stream.data.bevel_factor_start,stream.data.bevel_factor_end=leave,max(go,.0001)
    outline.hide_render=not 0<ink or t>=FLASH; outline.data.bevel_factor_end=max(ink,.0001); level(neon2,4+5*part(t,4.3,FLASH))
    # The spark at the tip of whatever is being drawn.
    where=HUB@tip(round_,k) if t<2.05 else tip(flight,go) if go<1 else DRAWN@tip(drawing,ink)
    lit=part(t,.05,.2)*(1-part(t,2.0,2.1)) if t<2.1 else part(t,3.4,3.5)*(t<FLASH)
    head.location=where; head.scale=(max(lit,.001),)*3; head.hide_render=lit<=0
    spark.location=where+Vector((0,-.25,.05)); fl.energy=60*lit
    # The flash, and the solid bolt, which turns once and rises to make room for the name.
    since=t-FLASH; bolt.hide_render=since<0
    if since>=0:
        turn=out3(part(t,FLASH,5.7)); up=smooth(part(t,FLASH+.1,5.3))
        bolt.location=(3.5,1.1,mix(.42,.74,up)); bolt.scale=(mix(.9,.82,up)*(1+.07*math.exp(-since*8)),)*3; bolt.rotation_euler=(R(90),R(-3),R(14+360*turn))
        glowin=.32+2.2*math.exp(-since*6); level(cu.materials[0],glowin)
        fl.energy=420*math.exp(-since*5); spark.location=(3.3,-.2,.8)
    glowlamp.data.energy=mix(mix(mix(15,45,part(t,.2,1)),130,part(t,1,2)),320,smooth(part(t,2,4.4)))+260*math.exp(-abs(since)*6)
    say=smooth(part(t,4.95,5.45)); word.hide_render=say<=0; level(white,.9); next(n for n in white.node_tree.nodes if n.type=='BSDF_PRINCIPLED').inputs['Alpha'].default_value=say; word.location=(3.45,1.1,-1.1-.1*(1-say))
    x,d,h,lx,lz=camera(t); cam.location=(x,-d,h); aim(cam,(lx,0,lz)); cam.data.dof.focus_distance=d+mix(3,1.9,smooth(part(t,3.4,4.4))); cam.data.dof.aperture_fstop=5
    t0=time.time(); r.filepath=path; bpy.ops.render.render(write_still=True); print('frame',f,'seconds',round(time.time()-t0,1),flush=True)
