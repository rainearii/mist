// Script markers and paths, painted over every kind of map. A lens turns map
// positions into canvas pixels; it leaves out what its view does not show.
namespace MapPins {
  export type Spot=[area:number,x:number,y:number,z:number];
  export interface Marker {area:number;x:number;y:number;z:number;color:string;size:number;label:string;}
  // A null point is a gap in the path.
  export interface Path {color:string;width:number;points:(Spot|null)[];}
  export interface Overlay {markers:Marker[];paths:Path[];}
  // Pixels, and how many of them one map unit covers there.
  export type Pixel=[x:number,y:number,unit:number];
  export interface Lens {
    at(spot:Spot):Pixel|undefined;
    line(from:Spot,to:Spot):[Pixel,Pixel]|undefined;
  }

  // One floor of one area, seen from above. x and y are the pixels of the map's 0,0.
  export function floor(area:number,z:number|undefined,x:number,y:number,step:number):Lens {
    const at=(s:Spot):Pixel|undefined=>
      s[0]===area && s[3]===z ? [x+s[1]*step,y-s[2]*step,step] : undefined;
    return {at,line(from,to) {
      const a=at(from),b=at(to);
      return a && b && [a,b];
    }};
  }

  // The player's room as a map or script asks for it: Mudlet's style number (1 red,
  // 2 yellow to blue, 3 own colours), its size in percent of the room, the hole in
  // percent of that, and the outer and inner colour as #rrggbbaa.
  export type Player=[style:number,size:number,hole:number,outer:string,inner:string];
  export const shades=([style,,,outer,inner]:Player)=>
    style===1 ? ["#ff0000ff","#ff0000ff"] : style===2 ? ["#0000ffff","#ffff00ff"] : [outer,inner];
  export function player(ctx:CanvasRenderingContext2D,x:number,y:number,room:number,look:Player) {
    const [outer,inner]=shades(look),none=(color:string)=>color.slice(0,7)+"00";
    // 100% goes around the corners of a room and its border. Never too small to find.
    const radius=Math.max(5,look[1]/200*(room+2)*Math.SQRT2);
    const hole=Math.min(96,look[2])/100; // a map file can hold more than a script may set
    const ring=ctx.createRadialGradient(x,y,0,x,y,radius);
    const stops:[number,string][]=hole
      ? [[0,none(inner)],[hole*.98,none(inner)],[hole*1.02,inner],[.98,outer],[1,none(outer)]]
      : [[0,inner],[.99,outer],[1,none(outer)]];
    for(const [at,color] of stops) ring.addColorStop(at,color);
    ctx.save();
    ctx.fillStyle=ring;
    ctx.beginPath();
    ctx.arc(x,y,radius,0,Math.PI*2);
    ctx.fill();
    ctx.restore();
  }

  export function paint(ctx:CanvasRenderingContext2D,overlay:Overlay|null|undefined,lens:Lens,light=false) {
    if(!overlay) return;
    ctx.save();
    ctx.setLineDash([]);
    ctx.globalAlpha=1;
    ctx.lineJoin=ctx.lineCap="round";
    for(const {color,width,points} of overlay.paths) {
      // One stroke, so a translucent path keeps one shade at its corners.
      ctx.beginPath();
      let x:number|undefined,y:number|undefined;
      for(let i=1;i<points.length;i++) {
        const from=points[i-1],to=points[i];
        const ends=from && to && lens.line(from,to);
        if(!ends) continue;
        const [a,b]=ends;
        if(a[0]!==x || a[1]!==y) ctx.moveTo(a[0],a[1]);
        ctx.lineTo(b[0],b[1]);
        [x,y]=b;
      }
      ctx.strokeStyle=ColorVision.mapLine(color,light);
      ctx.lineWidth=width;
      ctx.stroke();
    }
    const seen:{marker:Marker;at:Pixel}[]=[];
    for(const marker of overlay.markers) {
      const at=lens.at([marker.area,marker.x,marker.y,marker.z]);
      if(at) seen.push({marker,at});
    }
    // Nearer pins cover farther ones.
    seen.sort((a,b)=>a.at[2]-b.at[2]);
    ctx.font="12px sans-serif";
    ctx.textAlign="center";
    ctx.textBaseline="bottom";
    ctx.strokeStyle="#0b1925";
    for(const {marker,at:[x,y,unit]} of seen) {
      // A pin with its tip on the spot, so the room stays readable.
      const r=Math.max(3,marker.size*unit/2);
      ctx.beginPath();
      ctx.arc(x,y-2*r,r,Math.PI*5/6,Math.PI/6);
      ctx.lineTo(x,y);
      ctx.closePath();
      ctx.fillStyle=marker.color;
      ctx.fill();
      ctx.lineWidth=1;
      ctx.stroke();
      if(!marker.label) continue;
      ctx.lineWidth=3;
      ctx.strokeText(marker.label,x,y-3*r-2);
      ctx.fillStyle="#e5edf6";
      ctx.fillText(marker.label,x,y-3*r-2);
    }
    ctx.restore();
  }
}
