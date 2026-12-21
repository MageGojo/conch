import { reduceMotion, Canvas, cleanup, computed, effect, PanResponder, Path2D, signal, View } from "nsh";
import { colors as c, fill, row } from "./theme";
import { call, error, message } from "./workspace";
import { Button } from "./Controls";

type Point = {x:number; y:number};
type Positions = Record<string,Point>;
export type Link = { id:string; color:string; online:boolean; offline:boolean };
const hub = "local";
const key = (id:string) => "host:" + id;
const H = 108, HUB_H = 184;
let writes = Promise.resolve();
function save(points:Positions, reset=false) {
  writes = writes.then(() => call<void>("graphLayout", {action:reset?"reset":"save",points}))
    .catch(e => error.set("布局未保存：" + message(e)));
}

// Restrict a gesture to its originating surface. Use page coordinates: the card
// itself moves under the pointer and local offsets would create feedback.
function drag(begin:()=>void, move:(dx:number,dy:number)=>void, end:(ok:boolean)=>void) {
  let start:Point = {x:0,y:0};
  return PanResponder.create({
    onStartShouldSetPanResponder:e=>{ start={x:e.pageX,y:e.pageY};return false; },
    onMoveShouldSetPanResponder: (e)=>Math.hypot(e.pageX-start.x,e.pageY-start.y)>3,
    onPanResponderGrant:e=>{begin();move(e.pageX-start.x,e.pageY-start.y);},
    onPanResponderMove:e=>move(e.pageX-start.x,e.pageY-start.y),
    onPanResponderRelease:()=>end(true),
    onPanResponderTerminate:()=>end(false),
  }).panHandlers;
}

export function GraphCanvas(p:{
  links: Link[]; hub: JSX.Element; node:(id:string)=>JSX.Element; empty:JSX.Element;
  reset:number;
}) {
  const area=signal({w:0,h:0}), anchors=signal<Positions>({}), pan=signal({x:0,y:0});
  const loaded=signal(false), active=signal(""), phase=signal(0), zoom=signal(1);
  const hubWidth=()=>area().w<720?204:264;
  const width=()=>area().w<720?274:352;
  let mounted=true, lastReset=p.reset;
  const ids=()=>p.links.map(v=>key(v.id));
  const defaults=computed(()=>{
    const a=area(), n=p.links.length;
    const rows=Math.max(1,Math.min(n,Math.floor((a.h-55)/(H+22))));
    const left=Math.max(18,Math.min(70,a.w*.06));
    const top=Math.max(20,(a.h-rows*(H+22)+22)/2-28);
    const x=Math.max(hubWidth()+left+42,Math.min(a.w-width()-left,left+hubWidth()+280));
    const points:Positions={[hub]:{x:left,y:Math.max(22,(a.h-HUB_H)/2-28)}};
    ids().forEach((k,i)=>points[k]={x:x+Math.floor(i/rows)*(width()+48),y:top+(i%rows)*(H+22)});
    return points;
  });
  const point=(k:string)=>anchors()[k] || defaults()[k] || {x:0,y:0};
  const pos=(k:string)=>({x:point(k).x*zoom()+pan().x,y:point(k).y*zoom()+pan().y});
  const bounds=computed(()=>{
    const keys=[hub,...ids()];
    const x=Math.min(...keys.map(k=>point(k).x))-24, y=Math.min(...keys.map(k=>point(k).y))-24;
    return {x,y,w:Math.max(...keys.map(k=>point(k).x+(k===hub?hubWidth():width())))-x+24,
      h:Math.max(...keys.map(k=>point(k).y+(k===hub?HUB_H:H)))-y+24};
  });
  function fit() {
    const b=bounds(), a=area();
    if(!a.w||!a.h)return;
    const z=Math.max(.12,Math.min(1,a.w/b.w,Math.max(1,a.h-36)/b.h));
    zoom.set(z);
    pan.set({x:(a.w-b.w*z)/2-b.x*z,y:(a.h-36-b.h*z)/2-b.y*z});
  }
  function magnify(factor:number){
    const next=Math.max(.12,Math.min(1.5,zoom()*factor));
    const ratio=next/zoom();
    pan.set({x:area().w/2*(1-ratio)+pan().x*ratio,y:area().h/2*(1-ratio)+pan().y*ratio});
    zoom.set(next);
  }
  let generation=0;
  writes.then(()=>call<Positions>("graphLayout",{action:"load"})).then(value=>{
    if(!mounted||generation)return;
    anchors.set(value || {});
    loaded.set(true);
  }).catch(e=>{if(mounted){error.set(message(e));loaded.set(true);}});
  let initial=true;
  effect(()=>{
    const a=area();
    if(loaded() && a.w && a.h && initial && p.links.length){
      initial=false;
      const b=bounds();
      if(b.x<0 || b.y<0 || b.x+b.w>a.w || b.y+b.h>a.h)fit();
    }
  });
  effect(()=>{
    if(p.reset!==lastReset){
      lastReset=p.reset;generation++;dirty=false;clearTimeout(timer);loaded.set(true);
      anchors.set({});pan.set({x:0,y:0});zoom.set(1);save({},true);fit();
    }
  });
  let dirty=false, timer: ReturnType<typeof setTimeout>|undefined;
  function flush(){
    clearTimeout(timer);
    if (dirty) {generation++;dirty=false;save(anchors());}
  }
  function handle(k:string){
    let start={x:0,y:0}, before:Positions={};
    return drag(()=>{
      flush();active.set(k);start=point(k);before=anchors();
      // Pin every visible peer, not just the one being moved. Poll and filtering
      // must not reshuffle its neighbours when a connection comes or goes.
      anchors.set({...defaults(),...before});
    },(dx,dy)=>{
      if(active()!==k)return;
      dirty=true;clearTimeout(timer);timer=setTimeout(flush,180);
      anchors.set({...anchors(),[k]:{x:Math.round(start.x+dx/zoom()),y:Math.round(start.y+dy/zoom())}});
    },ok=>{
      if(active()!==k)return;
      if(ok)flush();else{dirty=false;clearTimeout(timer);anchors.set(before);save(before);}
      active.set("");
    });
  }
  let origin={x:0,y:0};
  const background=drag(()=>{origin=pan();active.set("pan");},
    (dx,dy)=>pan.set({x:origin.x+dx,y:origin.y+dy}),ok=>{if(!ok)pan.set(origin);active.set("");});
  const mapBounds=computed(()=>{
    const b=bounds(), left=-pan().x/zoom(), top=-pan().y/zoom();
    const x=Math.min(b.x,left), y=Math.min(b.y,top);
    return {x,y,w:Math.max(b.x+b.w,left+area().w/zoom())-x,h:Math.max(b.y+b.h,top+area().h/zoom())-y};
  });
  const mini=()=>Math.min(132/mapBounds().w,72/mapBounds().h);
  const overview=drag(()=>{origin=pan();active.set("map");},
    (dx,dy)=>pan.set({x:origin.x-dx*zoom()/mini(),y:origin.y-dy*zoom()/mini()}),
    ok=>{if(!ok)pan.set(origin);active.set("");});
  const hubHandle=handle(hub);
  let frame=0, previous=0;
  function tick(time:number){
    if(!mounted)return;
    if(time-previous>=(active()?15:44)){
      previous=time;phase.set((time%1700)/1700);
    }
    frame=requestAnimationFrame(tick);
  }
  const animate=computed(()=>!reduceMotion() && (p.links.some(l=>l.online && !l.offline)||!!active()));
  effect(()=>{
    if(animate()&&!frame)frame=requestAnimationFrame(tick);
    if(!animate()&&frame){cancelAnimationFrame(frame);frame=0;}
  });
  cleanup(()=>{flush();mounted=false;if(frame)cancelAnimationFrame(frame);});
  const style=(id:string,w:number,h:number)=>({
    position:"absolute" as const, width:w,height:h,
    left:pos(id).x+w*(zoom()-1)/2,top:pos(id).y+h*(zoom()-1)/2,
    transform:[{scale:zoom()}],zIndex:active()===id?4:2,
    cursor:active()===id?"grabbing" as const:"grab" as const,
  });
  return (
    <View testID="graph-canvas" style={{...fill,overflow:"hidden",backgroundColor:c().canvas}}
      onLayout={({bounds})=>area.set({w:bounds.size.width,h:bounds.size.height})}>
      <View testID="graph-pan" {...background} style={{...fill,cursor:active()==="pan"?"grabbing":"grab"}}>
        <Canvas style={fill} draw={(ctx,s)=>{
          const step=36*Math.max(.55,zoom());
          ctx.strokeStyle=c().subtle;ctx.lineWidth=.55;ctx.beginPath();
          for(let x=pan().x%step;x<s.width;x+=step){ctx.moveTo(x,0);ctx.lineTo(x,s.height);}
          for(let y=pan().y%step;y<s.height;y+=step){ctx.moveTo(0,y);ctx.lineTo(s.width,y);}
          ctx.stroke();
          const z=zoom(), home=pos(hub), t=phase();
          function dot(x:number,y:number,r:number,paint:string){
            ctx.fillStyle=paint;ctx.beginPath();ctx.arc(x,y,r,0,Math.PI*2);ctx.fill();
          }
          p.links.forEach((link,i)=>{
            const k=key(link.id), dst=pos(k);
            const right=dst.x+width()*z*.5>=home.x+hubWidth()*z*.5;
            const x0=home.x+(right?hubWidth()*z:0),x1=dst.x+(right?0:width()*z);
            const y0=home.y+z*(HUB_H/2+Math.min(25,118/p.links.length)*(i-(p.links.length-1)/2));
            const y1=dst.y+H*z/2;
            const d=Math.max(5,Math.abs(x1-x0)*.52)*(right?1:-1);
            const bend=new Path2D("M"+x0+" "+y0+" C"+(x0+d)+" "+y0+" "+(x1-d)+" "+y1+" "+x1+" "+y1);
            const moving=active()===hub||active()===k;
            if(moving||link.online){ctx.strokeStyle=link.color+"20";ctx.lineWidth=moving?9:5;ctx.stroke(bend);}
            ctx.strokeStyle=link.color;ctx.lineWidth=moving?2.8:1.8;
            ctx.setLineDash(link.offline?[5,6]:[]);ctx.stroke(bend);ctx.setLineDash([]);
            dot(x0,y0,4,link.color);dot(x1,y1,4,link.color);
            if(!reduceMotion()&&(link.online||moving)){
              const u=(t+i*.23)%1,b=1-u;
              const x=b*b*b*x0+3*b*b*u*(x0+d)+3*b*u*u*(x1-d)+u*u*u*x1;
              const y=b*b*(1+2*u)*y0+u*u*(3-2*u)*y1;
              dot(x,y,moving?6:4,link.color);dot(x,y,1.7,c().surface);
            }
          });
        }}/>
      </View>
      {loaded()?<View {...hubHandle} testID="drag-local" style={style(hub,hubWidth(),HUB_H)}>{p.hub}</View>:null}
      <Each of={loaded()?p.links:[]} key={v=>v.id}>{item=>{
        const id=item().id,k=key(id), handlers=handle(k);
        return <View testID={"drag-"+id} {...handlers} style={style(k,width(),H)}>{p.node(id)}</View>;
      }}</Each>
      {loaded()&&!p.links.length?<View style={{position:"absolute",right:20,top:32,width:Math.min(318,area().w*.45),zIndex:3}}>{p.empty}</View>:null}
      <View style={{position:"absolute",bottom:14,left:15,zIndex:5,...row,padding:4,gap:4,
        backgroundColor:c().surface,borderColor:c().line,borderWidth:1,borderRadius:9}}>
        <Button compact text="−" id="graph-minus" click={()=>magnify(.8)}/>
        <Button compact text={Math.round(zoom()*100)+"%"} click={()=>magnify(1/zoom())}/>
        <Button compact text="＋" id="graph-plus" click={()=>magnify(1.25)}/>
        <Button compact text="适应画布" icon="panel" id="graph-fit" click={fit}/>
      </View>
      <View testID="minimap" {...overview} style={{position:"absolute",bottom:14,right:14,width:150,height:90,zIndex:5,
        backgroundColor:c().surface,borderColor:c().line,borderWidth:1,borderRadius:9,overflow:"hidden",cursor:"grab"}}>
        <Canvas style={fill} draw={(ctx,s)=>{
          const b=mapBounds(), k=mini(), x=(s.width-b.w*k)/2-b.x*k,y=(s.height-b.h*k)/2-b.y*k;
          for(const id of [hub,...ids()]){
            const a=point(id);
            ctx.fillStyle=id===hub?c().brand:p.links.find(l=>key(l.id)===id)?.color||c().muted;
            ctx.fillRect(x+a.x*k,y+a.y*k,(id===hub?hubWidth():width())*k,(id===hub?HUB_H:H)*k);
          }
          const x0=x-pan().x*k/zoom(),y0=y-pan().y*k/zoom();
          ctx.fillStyle=c().accent+"13";ctx.fillRect(x0,y0,area().w*k/zoom(),area().h*k/zoom());
          ctx.strokeStyle=c().accent;ctx.lineWidth=1.4;
          ctx.strokeRect(x0,y0,area().w*k/zoom(),area().h*k/zoom());
        }}/>
      </View>
    </View>
  );
}
