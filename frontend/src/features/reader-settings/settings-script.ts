/**
 * Sets what the reader chose before the first picture; does the same as `applySettings`.
 * It holds none of the five characters that React would escape in the text of an element.
 */
export const SETTINGS_SCRIPT =
  "(function(){var s={};try{var r=localStorage.getItem(`vc_reader`);s=(r===null||r.slice(200)?0:JSO" +
  "N.parse(r))||{}}catch(e){}function g(k,l){return l.includes(s[k])?s[k]:l[0]}var h=document.docum" +
  "entElement,t=g(`theme`,[`system`,`light`,`sepia`,`night`]);function m(n,v){if(v)h.setAttribute(`" +
  "data-`+n,v);else h.removeAttribute(`data-`+n)}function p(n,v){h.style.setProperty(`--reader-`+n," +
  "v)}if(t===`system`)t=matchMedia(`(prefers-color-scheme: dark)`).matches?`night`:0;m(`theme`,t===" +
  "`light`?0:t);m(`reader-font`,g(`font`,[`serif`,`sans`])===`sans`?`sans`:0);m(`reader-edge-tap`,g" +
  "(`edgeTap`,[false,true])?`on`:0);m(`reader-comments`,g(`comments`,[true,false])?0:`off`);p(`size" +
  "`,g(`size`,[18,16,17,19,20,21,22,23,24,25,26])+`px`);p(`line`,String(g(`line`,[1.75,1.5,2])));p(" +
  "`width`,g(`width`,[680,560,800])+`px`);p(`align`,g(`align`,[`left`,`justify`]))})()";

/** For a policy without 'unsafe-inline'. Changes with every letter above. */
export const SETTINGS_SCRIPT_HASH = "sha256-Wz/XiPfSHyKLv8ZlAYWAp8Bjly4gg0LhmvTrrGe3B3Y=";
