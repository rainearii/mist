// Contrast of every visible, enabled text button against the backgrounds painted behind it.
// With `all`, also of every other element with text of its own. Pass it to locator.evaluate().
export function readability(root,all=false) {
  const parse = text=>{
    // A mixed color is written as color(srgb 0.7 0.8 0.8).
    const scale = text.startsWith("color(") ? 255 : 1;
    const [r,g,b,a=1] = text.match(/[\d.]+/g).map(Number);
    return [r*scale,g*scale,b*scale,a];
  };
  const over = (top,under)=>under.map((v,i)=>i===3 ? 1 : top[i]*top[3]+v*(1-top[3]));
  const luminance = ([r,g,b])=>[r,g,b].reduce((sum,v,i)=>{
    v /= 255;
    return sum+[.2126,.7152,.0722][i]*(v<=.04045 ? v/12.92 : ((v+.055)/1.055)**2.4);
  },0);
  return [...root.querySelectorAll(all ? "*" : "button:enabled")]
    .filter(node=>node.matches("button:enabled") ? node.innerText.trim() :
      !node.matches(":disabled,option") && [...node.childNodes].some(n=>n.nodeType===3 && n.data.trim()))
    // The marks of Find are a clear copy of the text, for the color behind its words.
    .filter(node=>node.checkVisibility() && !node.closest("[id$=-marks]"))
    .map(button=>{
      const chain = [];
      for (let node=button;node;node=node.parentElement) chain.unshift(node);
      const back = chain.reduce((under,node)=>over(parse(getComputedStyle(node).backgroundColor),under),[255,255,255,1]);
      const text = luminance(over(parse(getComputedStyle(button).color),back));
      const base = luminance(back);
      const ratio = (Math.max(text,base)+.05)/(Math.min(text,base)+.05);
      return [button.id || button.innerText.trim(),Math.round(ratio*100)/100];
    });
}
// The larger areas that are dark in the light theme or light in the dark one. Filled buttons and
// color samples have colors of their own, as has what matches `own`. Pass it to locator.evaluate().
export function offTheme(root,{theme,own}) {
  const found = [root,...root.querySelectorAll("*")].filter(node=>{
    if (!node.checkVisibility() || node.closest("button,input[type=color]"+(own ? ","+own : ""))) return false;
    const color = getComputedStyle(node).backgroundColor;
    const [r,g,b,a=1] = color.match(/[\d.]+/g).map(Number);
    const box = node.getBoundingClientRect(), light = (r*.3+g*.59+b*.11)/(color.startsWith("color(") ? 1 : 255);
    return a>.5 && box.width*box.height>1500 && (theme==="light" ? light<.5 : light>.5);
  }).map(node=>(node.id ? "#"+node.id : node.tagName.toLowerCase()+"."+node.className)+" "+getComputedStyle(node).backgroundColor);
  return [...new Set(found)].slice(0,8);
}
