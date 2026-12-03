(function(){
  var shown=false;
  function info(){
    var s='';
    try{var c=document.createElement('canvas'),g=c.getContext('webgl2');
      if(!g) return 'WebGL2 없음';
      var d=g.getExtension('WEBGL_debug_renderer_info');
      s+='GPU: '+(d?g.getParameter(d.UNMASKED_RENDERER_WEBGL):g.getParameter(g.RENDERER));
      s+=' · 텍스처 '+g.getParameter(g.MAX_TEXTURE_IMAGE_UNITS)+'/'+g.getParameter(g.MAX_VERTEX_TEXTURE_IMAGE_UNITS)+'/'+g.getParameter(g.MAX_COMBINED_TEXTURE_IMAGE_UNITS);
      s+=' · float '+(!!g.getExtension('EXT_color_buffer_float'))+'/'+(!!g.getExtension('EXT_float_blend'));
    }catch(e){s+='GPU 정보 실패: '+e.message}
    return s+' · '+navigator.userAgent;
  }
  function esc(t){return String(t).replace(/[&<>]/g,function(c){return{'&':'&amp;','<':'&lt;','>':'&gt;'}[c]})}
  window.__labErr=function(msg){
    if(shown||window.__reloading||String(msg).indexOf('__reload')>=0) return; shown=true;
    var box=document.createElement('div');
    box.style.cssText='position:fixed;left:12px;right:12px;bottom:12px;z-index:99;background:#2a1215;color:#ffd9d9;border:1px solid #c0444c;border-radius:8px;padding:12px 14px;font:13px/1.5 system-ui,sans-serif;max-height:45vh;overflow:auto;white-space:pre-wrap;user-select:text';
    box.innerHTML='<b>시작 중 오류가 났어요.</b> 아래 글을 전부 복사해서 보내 주세요.\n\n'+esc(String(msg).slice(0,3000))+'\n\n'+esc(info());
    (document.body||document.documentElement).appendChild(box);
  };
  window.addEventListener('error',function(e){window.__labErr((e.error&&e.error.stack)||e.message||e)});
  window.addEventListener('unhandledrejection',function(e){window.__labErr((e.reason&&e.reason.stack)||e.reason)});
})();
