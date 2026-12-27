// Contrast of every visible, enabled text button against the backgrounds painted behind it.
// With `all`, also of every other element with text of its own. Pass it to locator.evaluate().
export function readability(root,all=false) {
  const parse = text=>{
    const [r,g,b,a=1] = text.match(/[\d.]+/g).map(Number);
    return [r,g,b,a];
  };
  const over = (top,under)=>under.map((v,i)=>i===3 ? 1 : top[i]*top[3]+v*(1-top[3]));
  const luminance = ([r,g,b])=>[r,g,b].reduce((sum,v,i)=>{
    v /= 255;
    return sum+[.2126,.7152,.0722][i]*(v<=.04045 ? v/12.92 : ((v+.055)/1.055)**2.4);
  },0);
  return [...root.querySelectorAll(all ? "*" : "button:enabled")]
    .filter(node=>node.matches("button:enabled") ? node.innerText.trim() :
      !node.matches(":disabled,option") && [...node.childNodes].some(n=>n.nodeType===3 && n.data.trim()))
    .filter(node=>node.checkVisibility())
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
