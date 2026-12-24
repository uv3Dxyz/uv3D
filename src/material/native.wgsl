
@group(3) @binding(0) var<storage, read> values:array<vec4f>;
@group(3) @binding(1) var<storage, read> node_tiles:array<u32>;

fn unit(a:vec3f)->vec3f { return a*inverseSqrt(max(dot(a,a),1e-20)); }
fn gray(x:f32)->vec4f {return vec4f(vec3f(x),1.);}
fn luma(c:vec3f)->f32{return dot(c,vec3f(0.2126,0.7152,0.0722));}
fn mix_shaders(a:vec4f,b:vec4f,t:f32)->vec4f{
    let alpha=mix(a.a,b.a,t);
    return vec4f(mix(a.rgb*a.a,b.rgb*b.a,t)/max(alpha,1e-8),alpha);
}
fn camera_axes()->mat3x3f{
    let m=transpose(scene.view_proj);
    let x=unit(m[0].xyz);
    let y=unit(m[1].xyz);
    return mat3x3f(x,y,cross(x,y));
}
// Visible-spectrum and blackbody swatches for the RGB preview.
fn wavelength(nm:f32)->vec3f{
    let red=smoothstep(490.,590.,nm)+0.4*(1.-smoothstep(380.,440.,nm));
    let green=smoothstep(440.,505.,nm)*(1.-smoothstep(580.,645.,nm));
    let blue=1.-smoothstep(460.,510.,nm);
    return vec3f(red,green,blue)*smoothstep(370.,420.,nm)*(1.-smoothstep(690.,790.,nm));
}
fn blackbody(k:f32)->vec3f{
    let t=clamp(k*0.01,8.,400.);
    let red=select(1.,1.29294*pow(max(t-60.,1.),-0.1332),t>66.);
    let green=select(0.39008*log(t)-0.63184,1.12989*pow(max(t-60.,1.),-0.07551),t>66.);
    let blue=select(0.54321*log(max(t-10.,1.))-1.19625,1.,t>=66.);
    let col=linear_rgb(saturate(vec3f(red,green,blue)));
    return col/max(luma(col),1e-5);
}
fn fresnel(cosine:f32,ior:f32)->f32 {
    let a=(1.-ior)/max(1.+ior,1e-5);
    return mix(a*a,1.,pow(1.-saturate(abs(cosine)),5.));
}
fn node_bsdf(input:Surface,c:vec3f,normal:vec3f,v:vec3f,r:f32,m:f32,specular:vec3f,vis:f32)->vec3f {
    let n=unit(normal);
    if scene.workbench.engine.x>0. {
        return eevee_surface(input,max(c,vec3f(0.)),n,v,r,m,specular,vis);
    }
    var color=display_rgb(c);
    if scene.shading.x>0.{
        let cam=transpose(scene.view_proj);
        let uv=0.5+0.497*vec2f(dot(n,normalize(cam[0].xyz))*scene.shading.y,-dot(n,normalize(cam[1].xyz)));
        color*=textureSampleLevel(captures,capture_filter,uv,i32(scene.shading.x),0.).rgb;
    }else if scene.workbench.studio.z==0.{
        color=studio_color(color,n,v,saturate(r),saturate(m));
    }
    let ao=select(input.ao,1.,scene.image.z!=0. || scene.workbench.studio.z>0.);
    return linear_rgb(color*shadow_factor(input.position,n)*ao);
}
fn coat_layer(input:Surface,under:vec3f,tint:vec3f,normal:vec3f,v:vec3f,rough:f32,ior:f32,amount:f32,vis:f32)->vec3f{
    if amount<=0. {return under;}
    let layer=node_bsdf(input,tint,normal,v,rough,1.,vec3f(0.04),vis);
    return mix(under,layer,saturate(amount)*fresnel(dot(normal,v),ior));
}
fn glass(c:vec3f,n:vec3f,v:vec3f,r:f32,ior:f32)->vec3f{
    if scene.workbench.engine.x==0. {return c;}
    let through=refract(-v,n,1./max(ior,1.));
    return mix(c*sky(through,r),sky(reflect(-v,n),r),fresnel(dot(n,v),ior));
}
fn bump(n:vec3f,p:vec3f,h:f32,strength:f32)->vec3f{
    let a=cross(dpdy(p),n);
    let b=cross(n,dpdx(p));
    let det=dot(dpdx(p),a);
    let gradient=a*dpdx(h)+b*dpdy(h);
    let perturbed=unit(max(abs(det),1e-12)*n-sign(det)*gradient);
    return unit(mix(n,perturbed,saturate(strength)));
}
fn tangent_basis(n:vec3f,p:vec3f,uv:vec2f)->mat3x3f{
    let dx=dpdx(uv);
    let dy=dpdy(uv);
    let hand=sign(dx.x*dy.y-dy.x*dx.y);
    let t=(dpdx(p)*dy.y-dpdy(p)*dx.y)*hand;
    let b=(dpdy(p)*dx.x-dpdx(p)*dy.x)*hand;
    let x=unit(t-n*dot(t,n));
    let y=cross(n,x);
    return mat3x3f(x,y*sign(dot(y,b)),n);
}
fn rotate_axis(a:vec3f,k:vec3f,angle:f32)->vec3f{
    let c=cos(angle);
    return a*c+cross(k,a)*sin(angle)+k*dot(k,a)*(1.-c);
}
fn euler(angles:vec3f)->mat3x3f{
    let c=cos(angles);
    let s=sin(angles);
    return mat3x3f(vec3f(c.y*c.z,c.y*s.z,-s.y),
        vec3f(s.x*s.y*c.z-c.x*s.z,s.x*s.y*s.z+c.x*c.z,s.x*c.y),
        vec3f(c.x*s.y*c.z+s.x*s.z,c.x*s.y*s.z-s.x*c.z,c.x*c.y));
}
fn hsv(c:vec3f)->vec3f{
    let k=vec4f(0.,-1./3.,2./3.,-1.);
    let p=select(vec4f(c.bg,k.wz),vec4f(c.gb,k.xy),c.g>=c.b);
    let q=select(vec4f(p.xyw,c.r),vec4f(c.r,p.yzx),c.r>=p.x);
    let d=q.x-min(q.w,q.y);
    return vec3f(abs(q.z+(q.w-q.y)/(6.*d+1e-9)),d/(q.x+1e-9),q.x);
}
fn rgb(h:vec3f)->vec3f{
    let p=abs(fract(h.x+vec3f(0.,2./3.,1./3.))*6.-3.);
    return h.z*mix(vec3f(1.),saturate(p-1.),h.y);
}
fn smoother(x:vec3f)->vec3f{
    let t=saturate(x);
    return t*t*t*(t*(6.*t-15.)+10.);
}
fn hsl(c:vec3f)->vec3f{
    let h=hsv(c);
    let l=h.z*(1.-0.5*h.y);
    return vec3f(h.x,(h.z-l)/max(min(l,1.-l),1e-8),l);
}
fn from_hsl(c:vec3f)->vec3f{
    let val=c.z+c.y*min(c.z,1.-c.z);
    return rgb(vec3f(c.x,2.*(1.-c.z/max(val,1e-8)),val));
}
fn adjust_hsv(c:vec3f,h:f32,s:f32,b:f32)->vec3f{
    let x=hsv(c);
    return rgb(vec3f(x.x+h-0.5,saturate(x.y*s),x.z*b));
}
fn hash3(p:vec3f)->vec3f {
    var a=fract(p*vec3f(0.1031,0.1030,0.0973));
    a+=dot(a,a.yxz+33.33);
    return fract((a.xxy+a.yxx)*a.zyx);
}
fn noise3(p:vec3f)->vec3f{
    let a=floor(p);
    let d=fract(p);
    let t=d*d*(3.-2.*d);
    let x=vec3f(1.,0.,0.);
    let y=x.zxy;
    let z=x.yzx;
    let near=mix(mix(hash3(a),hash3(a+x),t.x),mix(hash3(a+y),hash3(a+x+y),t.x),t.y);
    let far=mix(mix(hash3(a+z),hash3(a+x+z),t.x),mix(hash3(a+y+z),hash3(a+x+y+z),t.x),t.y);
    return mix(near,far,t.z);
}
fn fractal(p:vec3f,detail:f32,rough:f32,lacunarity:f32,distort:f32)->vec3f{
    var q=p;
    if distort!=0. {q+=(noise3(p+13.8)*2.-1.)*distort;}
    var total=vec3f(0.);
    var amp=1.;
    var weight=0.;
    for(var i=0;i<16;i++){
        let f=saturate(max(detail,0.)+1.-f32(i));
        if f<=0. {break;}
        total+=noise3(q)*(amp*f);
        weight+=amp*f;
        q=q*lacunarity+vec3f(17.7);
        amp*=saturate(rough);
    }
    return total/max(weight,0.001);
}
struct Cell { d:f32, second:f32, color:vec3f, point:vec3f }
fn cells(p:vec3f,jitter:f32,flat:bool)->Cell{
    var best=Cell(1e8,1e8,vec3f(0.),vec3f(0.));
    for(var i=0;i<27;i++){
        if flat && i/9!=1 {continue;}
        let key=floor(p)+vec3f(f32(i%3),f32(i/3%3),f32(i/9))-1.;
        let offset=hash3(key);
        var point=key+0.5+(offset-0.5)*jitter;
        if flat {point.z=p.z;}
        let d=distance(point,p);
        if d<best.d {best=Cell(d,best.d,offset,point);}
        else {best.second=min(d,best.second);}
    }
    return best;
}
fn brick(p:vec2f,size:vec2f,width:f32,soft:f32,offset:f32)->vec2f{
    let pitch=max(size,vec2f(1e-5));
    let q=p/pitch;
    let brick_uv=q+vec2f(fract(floor(q.y)*offset),0.);
    let edge=(0.5-abs(fract(brick_uv)-0.5))*pitch;
    return vec2f(hash3(vec3f(floor(brick_uv),3.)).x,1.-smoothstep(width,width+max(soft*width,1e-6),min(edge.x,edge.y)));
}
// Each pair is a knot (position in x) followed by its linear RGBA value.
fn curve(start:u32,count:u32,mode:u32,t:f32)->vec4f{
    var i=start;
    let end=start+2u*(count-1u);
    if t<values[start].x {return values[start+1u];}
    while i<end && values[i+2u].x<=t {i+=2u;}
    let a=values[i+1u];
    if i==end || mode==1u {return a;}
    let b=values[i+3u];
    let u=saturate((t-values[i].x)/max(values[i+2u].x-values[i].x,1e-8));
    if mode==2u {return mix(a,b,u*u*(3.-2.*u));}
    let prev=values[max(i,start+2u)-1u];
    let next=values[min(i+4u,end)+1u];
    if mode==3u {return 0.5*(2.*a+u*(b-prev+u*(2.*prev-5.*a+4.*b-next+u*(3.*(a-b)+next-prev))));}
    if mode==4u {return (prev+4.*a+b+u*(3.*(b-prev)+u*(3.*(prev-2.*a+b)+u*(3.*(a-b)+next-prev))))/6.;}
    return mix(a,b,u);
}

fn sample_map(tex:texture_2d_array<f32>,index:u32,tiled:bool,coords:vec2f,extend:u32,nearest:bool,data:bool)->vec4f{
    let dx=dpdx(coords)*vec2f(1.,-1.);
    let dy=dpdy(coords)*vec2f(1.,-1.);
    var layer=0i;
    var q=fract(coords);
    if tiled {
        let tile=floor(coords);
        if any(tile<vec2f(0.)) || tile.x>=10. || tile.y>=900. {return vec4f(0.);}
        let id=u32(tile.x+10.*tile.y);
        if id>=8999u {return vec4f(0.);}
        layer=i32(node_tiles[index*8999u+id])-1;
        if layer<0 {return vec4f(0.);}
    }else if extend==1u{q=saturate(coords);}
    else if extend==2u{
        if any(coords<vec2f(0.))||any(coords>vec2f(1.)){return vec4f(0.);}
        q=coords;
    }else if extend==3u{q=1.-abs(fract(coords*0.5)*2.-1.);}
    q.y=1.-q.y;
    var color=vec4f(0.);
    if nearest{
        let size=vec2f(textureDimensions(tex));
        color=textureLoad(tex,vec2i(min(q*size,size-1.)),layer,0);
    }else{
        color=textureSampleGrad(tex,image_filter,q,layer,dx,dy);
    }
    return vec4f(select(linear_rgb(color.rgb),color.rgb,data),color.a);
}
fn spherical(d:vec3f)->vec2f{
    return vec2f(0.5-atan2(d.y,d.x)/6.2831853,0.5+asin(clamp(unit(d).z,-1.,1.))/3.14159265);
}
