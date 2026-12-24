
fn integer_gcd(x:f32,y:f32)->f32{
    var a=u32(abs(x));
    var b=u32(abs(y));
    while b!=0u{let next=a%b;a=b;b=next;}
    return f32(a);
}
fn multi_noise(p:vec3f,detail:f32,rough:f32,lacunarity:f32,distort:f32,offset:f32,gain:f32,mode:u32)->vec3f{
    var q=p+(noise3(p+13.8)*2.-1.)*distort;
    var total=select(vec3f(0.),vec3f(1.),mode==1u);
    var weight=vec3f(1.);
    var amp=1.;
    for(var i=0;i<16;i++){
        let part=saturate(detail+1.-f32(i));
        if part<=0.{break;}
        let sample_value=noise3(q)*2.-1.;
        let strength=part*amp;
        if mode==1u{total*=1.+strength*sample_value;}
        else if mode==2u{
            let ridge=offset-abs(sample_value);
            let signal=ridge*ridge*weight;
            total+=strength*signal;
            weight=saturate(signal*gain);
        }else if mode==3u{
            let signal=weight*strength*(sample_value+offset);
            total+=signal;
            weight=saturate(signal*gain);
        }else{
            total+=strength*(sample_value+offset)*select(total,vec3f(1.),i==0);
        }
        q=q*lacunarity+vec3f(17.7);
        amp*=saturate(rough);
    }
    return total;
}
// Native geometry queries. The prepass provides camera-visible normals,
// depth and object IDs in both shading modes.
fn viewport_uv(input:Surface)->vec2f{
    return input.projected.xy/input.projected.w*vec2f(0.5,-0.5)+0.5;
}
fn wire_mask(input:Surface,size:f32,pixels:bool)->f32{
    let b=input.bary;
    let dist=b/max(sqrt(dpdx(b)*dpdx(b)+dpdy(b)*dpdy(b)),vec3f(1e-8));
    let px=min(dist.x,min(dist.y,dist.z));
    let scale=max(1e-8,min(length(dpdx(input.position)),length(dpdy(input.position))));
    let width=select(size/scale,size,pixels)*0.5;
    return select(0.,1.-smoothstep(width-0.5,width+0.5,px),size>0.);
}
fn bevel(input:Surface,n:vec3f,r:f32,samples:u32)->vec3f{
    if r<=0. {return n;}
    let dims=vec2f(textureDimensions(surface_depth));
    let center=viewport_uv(input)*dims;
    let scale=2.*input.projected.w/(dims.y*length(transpose(scene.view_proj)[1].xyz));
    let radius=clamp(r/scale,0.,128.);
    var total=n;
    for(var i=0u;i<samples;i++){
        let angle=f32(i)*2.399963;
        let q=floor(center+vec2f(cos(angle),sin(angle))*radius*sqrt((f32(i)+0.5)/f32(samples)));
        if any(q<vec2f(0.))||any(q>=dims){continue;}
        let data=textureLoad(surfaces,vec2i(q),0);
        if data.y!=u32(abs(input.object)){continue;}
        let p=unproject(((q+0.5)/dims-0.5)*vec2f(2.,-2.),textureLoad(surface_depth,vec2i(q),0));
        total+=unpack4x8snorm(data.x).xyz*saturate(1.-distance(p,input.position)/r);
    }
    return unit(total);
}
struct ScreenHit {id:u32, travel:f32, point:vec3f, normal:vec3f,slot:u32,corner:u32,bary:vec3f}
fn trace_screen(input:Surface,start:vec3f,ray:vec3f,extent:f32,local:bool)->ScreenHit{
    let dims=vec2f(textureDimensions(surface_depth));
    let dir=unit(ray);
    let far=max(extent,0.);
    let step_size=far/48.;
    let bias=max(0.0001,2.*input.projected.w/(dims.y*length(transpose(scene.view_proj)[1].xyz)));
    var last=-1.;
    for(var i=1;i<=48;i++){
        let t=f32(i)*step_size;
        let p=start+dir*t;
        let clip=scene.view_proj*vec4f(p,1.);
        if clip.w<=0.{continue;}
        let q=floor((clip.xy/clip.w*vec2f(0.5,-0.5)+0.5)*dims);
        if any(q<vec2f(0.))||any(q>=dims){continue;}
        let depth=textureLoad(surface_depth,vec2i(q),0);
        if depth>=1.{last=-1.;continue;}
        let world=unproject(((q+0.5)/dims-0.5)*vec2f(2.,-2.),depth);
        let dz=dot(world-p,toward_eye(p));
        if last<=0. && dz>=0. && dz<step_size*1.5+bias && distance(world,start)>bias*1.5 {
            let data=textureLoad(surfaces,vec2i(q),0);
            if data.y!=0u && (!local||data.y==u32(abs(input.object))){
                return ScreenHit(data.y,distance(world,start),world,unit(unpack4x8snorm(data.x).xyz),data.y-1u,0u,vec3f(0.));
            }
        }
        last=dz;
    }
    return ScreenHit(0u,far,start+dir*far,vec3f(0.),0u,0u,vec3f(0.));
}
fn trace_scene(input:Surface,start:vec3f,ray:vec3f,extent:f32,local:bool)->ScreenHit{
    let bounds=ray_bounds();
    if bounds.x==0u{return trace_screen(input,start,ray,extent,local);}
    let dir=unit(ray);
    let inv=select(vec3f(1e20),1./dir,abs(dir)>vec3f(1e-12));
    let bias=max(1e-5,1e-6*length(start));
    let far=max(extent,0.);
    var closest=ScreenHit(0u,far,start+dir*far,vec3f(0.),0u,0u,vec3f(0.));
    var node=bounds.x;
    while node<bounds.y{
        let lo=values[node];
        let hi=values[node+1u];
        let p=(lo.xyz-vec3f(bias)-start)*inv;
        let q=(hi.xyz+vec3f(bias)-start)*inv;
        let a=min(p,q);
        let b=max(p,q);
        let near=max(max(a.x,a.y),max(a.z,0.));
        let end=min(min(b.x,b.y),min(b.z,closest.travel));
        if near>end{node=u32(lo.w);continue;}
        node+=2u;
        for(var i=0u;i<u32(hi.w);i++){
            let origin=values[node];
            let e1=values[node+1u];
            let e2=values[node+2u];
            node+=3u;
            if local && u32(origin.w)!=u32(abs(input.object)){continue;}
            let x=e1.xyz-origin.xyz;
            let y=e2.xyz-origin.xyz;
            let h=cross(dir,y);
            let det=dot(x,h);
            if abs(det)<1e-12{continue;}
            let s=start-origin.xyz;
            let u=dot(s,h)/det;
            if u<0.||u>1.{continue;}
            let k=cross(s,x);
            let v=dot(k,dir)/det;
            if v<0.||u+v>1.{continue;}
            let t=dot(k,y)/det;
            if t>bias&&t<closest.travel{
                closest=ScreenHit(u32(origin.w),t,start+dir*t,unit(cross(x,y)),u32(e1.w),u32(e2.w),vec3f(1.-u-v,u,v));
            }
        }
    }
    return closest;
}
fn hit_surface(input:Surface,hit:ScreenHit)->Surface{
    if hit.id==0u{return input;}
    var target_surface=input;
    target_surface.position=hit.point;
    target_surface.normal=hit.normal;
    target_surface.local_pos=(transpose(parts[hit.slot].normal)*vec4f(hit.point,1.)).xyz;
    target_surface.color=parts[hit.slot].color;
    target_surface.object=f32(hit.id);
    target_surface.slot=hit.slot;
    target_surface.bary=hit.bary;
    target_surface.vertex_id=hit.corner;
    target_surface.projected=scene.view_proj*vec4f(hit.point,1.);
    return target_surface;
}
fn portal(hit:ScreenHit,ray:vec3f)->vec3f{
    if hit.id>0u && hit.slot<arrayLength(&parts){
        return linear_rgb(parts[hit.slot].color.rgb)*(0.35+0.65*saturate(dot(hit.normal,scene.workbench.sun.xyz)));
    }
    if scene.workbench.engine.x>0.{return sky(unit(ray),0.);}
    return mix(vec3f(0.08),vec3f(0.5,0.64,0.85),saturate(unit(ray).z*0.5+0.5));
}
fn hair_surface(input:Surface,n:vec3f,v:vec3f,c:vec3f,t:vec3f,rough:f32,radial_r:f32,ior:f32,coat:f32,offset:f32,transmit:bool,visibility:f32)->vec3f{
    let tangent=unit(select(cross(n,select(vec3f(0.,0.,1.),vec3f(0.,1.,0.),abs(n.z)>0.98)),t,dot(t,t)>1e-8));
    let light=scene.workbench.sun.xyz;
    let h=unit(light+v);
    let spec=pow(sqrt(saturate(1.-pow(abs(dot(tangent,h)+offset),2.))),2./max(rough*rough,0.005));
    let shift=pow(saturate(abs(dot(n,h))),1./max(radial_r,0.05));
    let strand=node_bsdf(input,c,select(n,-n,transmit),v,rough,0.,vec3f(fresnel(1.,ior)),visibility);
    return strand+vec3f((0.2+coat)*spec*shift*visibility);
}
fn radial(p:vec2f,sides:f32,roundness:f32,normalized:bool)->vec4f{
    let count=max(1.,round(sides));
    let width=6.283185307/count;
    let angle=atan2(p.y,p.x);
    let index=floor(angle/width+0.5);
    let a=angle-index*width;
    let radius=length(p);
    let x=mix(cos(a),1.,saturate(roundness))*radius;
    let y=sin(a)*radius;
    let q=select(vec2f(x,y),vec2f(x,a/width+0.5),normalized);
    return vec4f(q,index-count*floor(index/count),width);
}
// A sparse convolution of Gaussian-windowed, oriented sinusoids.
fn gabor(p:vec3f,freq:f32,anisotropy:f32,axis:vec3f,planar:bool)->vec3f{
    var total=vec2f(0.);
    let q=select(p,vec3f(p.xy,0.),planar);
    for(var i=0;i<27;i++){
        if planar&&i/9!=1{continue;}
        let cell=floor(q)+vec3f(f32(i%3),f32(i/3%3),f32(i/9))-1.;
        let seed=hash3(cell+1.31);
        var delta=q-cell-seed;
        var random_dir=hash3(cell+7.82)*2.-1.;
        if planar{delta.z=0.;random_dir.z=0.;}
        let dir=unit(mix(random_dir,unit(axis),saturate(anisotropy)));
        let angle=6.2831853*(freq*dot(delta,dir)+seed.z);
        total+=exp(-3.14159265*dot(delta,delta))*vec2f(cos(angle),sin(angle));
    }
    return vec3f(saturate(total.x*0.5+0.5),atan2(total.y,total.x)/6.2831853+0.5,length(total));
}
fn axis_lookup(first:u32,count:u32,angle:f32)->f32{
    if count==1u{return 0.;}
    var lo=0u;
    var hi=count-1u;
    while hi>lo+1u{
        let mid=(lo+hi)/2u;
        if values[first+mid].x>angle{hi=mid;}else{lo=mid;}
    }
    let a=values[first+lo].x;
    return f32(lo)+saturate((angle-a)/max(values[first+hi].x-a,1e-8));
}
fn ies_sample(d:vec3f,start:u32,nv:u32,nh:u32)->f32{
    let theta=degrees(acos(clamp(-unit(d).z,-1.,1.)));
    if theta<values[start].x||theta>values[start+nv-1u].x{return 0.;}
    var phi=degrees(atan2(d.y,d.x));
    if phi<0.{phi+=360.;}
    let end=values[start+nv+nh-1u].x;
    if end<=180.{phi=min(phi,360.-phi);}
    if end<=90.{phi=min(phi,180.-phi);}
    let x=axis_lookup(start,nv,theta);
    let y=axis_lookup(start+nv,nh,phi);
    let a=start+nv+nh+nv*u32(y);
    let b=a+select(0u,nv,u32(y)+1u<nh);
    let x0=u32(x);
    let x1=min(nv-1u,x0+1u);
    return mix(mix(values[a+x0].x,values[a+x1].x,fract(x)),mix(values[b+x0].x,values[b+x1].x,fract(x)),fract(y));
}

fn volume_length(input:Surface,generated:vec3f,span:vec3f,v:vec3f)->f32{
    if ray_bounds().x>0u{
        let hit=trace_scene(input,input.position,-v,1e6,true);
        if hit.id>0u{return hit.travel;}
    }
    let ray=(transpose(parts[input.slot].normal)*vec4f(-v,0.)).xyz;
    let room=select(generated,1.-generated,ray>vec3f(0.))*span;
    let distances=select(vec3f(1e6),room/max(abs(ray),vec3f(1e-6)),abs(ray)>vec3f(1e-6));
    let thickness=min(distances.x,min(distances.y,distances.z));
    return select(thickness,1.,thickness<=0.00001);
}
fn phase_function(c:f32,g0:f32,kind:u32,back:f32,alpha:f32,ior:f32,diameter:f32)->f32{
    var g=clamp(g0,-0.95,0.95);
    if kind==1u{return 0.75*(1.+c*c);}
    if kind==3u{g=clamp(1.-1./max(1.,diameter*ior),0.,0.92);}
    if kind==4u{g=clamp(1.-back*2.,-0.9,0.9);}
    var phase=(1.-g*g)/pow(max(1.+g*g-2.*g*c,0.001),1.5);
    if kind==2u{phase*=(1.+alpha*c*c)/(1.+alpha*(1.+2.*g*g)/3.);}
    return phase;
}
fn medium(absorb:vec3f,scatter:vec3f,emission:vec3f,phase:f32,path:f32)->vec4f{
    let sigma=max(absorb+scatter,vec3f(1e-5));
    let trans=exp(-sigma*path);
    let incoming=vec3f(0.18)+vec3f(1.,0.95,0.89)*phase*0.45;
    let radiance=(emission+incoming*scatter)*(1.-trans)/sigma;
    let alpha=saturate(max(1.-luma(trans),luma(radiance)));
    return vec4f(radiance/max(alpha,1e-6),alpha);
}
fn absorption(c:vec3f,density:f32,path:f32)->vec4f{
    let trans=exp(-(1.-saturate(c))*max(density,0.)*path);
    let lo=min(trans.x,min(trans.y,trans.z));
    return vec4f((trans-lo)/max(1.-lo,1e-6),1.-lo);
}
fn composite_volume(base:vec4f,volume:vec4f)->vec4f{
    let alpha=volume.a+base.a*(1.-volume.a);
    return vec4f((volume.rgb*volume.a+base.rgb*base.a*(1.-volume.a))/max(alpha,1e-6),alpha);
}
