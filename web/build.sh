cd /home/user/shardlab && python3 - <<'PY'
L=open('v4.html').read().split('\n')
head='\n'.join(L[:217])
R=[('2D 물성 · 관통 샌드박스','GPU 입자 물리 · 관통 샌드박스'),
   ('<option value="mbt">전차 장갑 시험</option>','<option value="mbt">전차 장갑 시험</option>\n        <option value="body">인체 시험</option>\n        <option value="nuke">원자로와 방사선</option>\n        <option value="chem">원소 반응</option>'),
   ('보기 <kbd>1</kbd>–<kbd>4</kbd>','보기 <kbd>1</kbd>–<kbd>5</kbd>'),
   ('<button type="button" data-v="4">열</button>','<button type="button" data-v="4">열</button><button type="button" data-v="5">방사선</button>')]
for a,b in R:
    assert a in head, a
    head=head.replace(a,b)
css='<style>.ptab{position:fixed;inset:0;background:rgba(5,7,10,.72);display:flex;align-items:center;justify-content:center;z-index:50;padding:12px}.ptab[hidden]{display:none}.ptab .box{background:var(--panel);border:1px solid var(--line);border-radius:10px;padding:14px;max-width:1100px;width:100%;max-height:100%;overflow:auto}.ptab .grid{display:grid;grid-template-columns:repeat(18,minmax(0,1fr));gap:3px}.ptab .el{aspect-ratio:1/1.1;border:1px solid var(--line);border-radius:4px;background:var(--panel-2);cursor:pointer;display:flex;flex-direction:column;align-items:center;justify-content:center;padding:1px;min-width:0;color:var(--fg);font-size:10px;line-height:1.1}.ptab .el b{font-size:15px;font-weight:600}.ptab .el small{font-size:9px;color:var(--dim);white-space:nowrap;overflow:hidden;max-width:100%}.ptab .el i{display:block;width:70%;height:3px;border-radius:2px;margin-top:2px}.ptab .el.no{opacity:.25;cursor:default}.ptab .el.l{border-color:var(--accent)}.ptab .el.r{box-shadow:inset 0 0 0 1px var(--cool)}.ptab .el.rad b{color:#9fe8a8}.ptab .top{display:flex;justify-content:space-between;align-items:center;margin-bottom:10px;gap:10px}.ptab .top p{margin:0;font-size:12.5px;color:var(--dim)}.ptab .gap{height:8px;grid-column:1/-1}@media (max-width:700px){.ptab .el b{font-size:11px}.ptab .el small{display:none}}</style>'
head=head.replace('</head>', css+'\n</head>') if '</head>' in head else head+'\n'+css
js=''.join(open('v5/'+f).read()+'\n' for f in ['a_mats.js','b_shaders.js','c_engine.js','d_items.js','e_main.js'])
open('v5/gpu.html','w').write(head+'\n<script>\n'+open('v5/z_err.js').read()+'</script>\n<script>\n'+js+'})();\n</script>\n')
open('/tmp/claude-0/chk.js','w').write(js+'})();')
PY
node --check /tmp/claude-0/chk.js && echo BUILD-OK
