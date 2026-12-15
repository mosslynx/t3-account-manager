import threading
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer

from playwright.sync_api import sync_playwright

server = ThreadingHTTPServer(
    ("127.0.0.1", 0), partial(SimpleHTTPRequestHandler, directory="dist")
)
threading.Thread(target=server.serve_forever, daemon=True).start()
with sync_playwright() as pw:
    b = pw.chromium.launch()
    p = b.new_page(viewport={"width": 1100, "height": 750}, reduced_motion="reduce")
    p.set_default_timeout(4000)
    errors = []
    p.on("pageerror", lambda e: errors.append(str(e)))
    p.add_init_script("""const instances=['Codex','工作账号 · Design','Studio Alpha','Dev Team','Antigravity'].map((name,i)=>({id:'a'+i,name,mode:i===4?'独立实例':i?'独立目录':'默认目录',driver:i===4?'antigravity':'codex',proxy:'http://127.0.0.1:'+(i===4?'18082':'18083'),enabled:true,protected:false}));
 window.mockInstances=instances;window.testRuns=[];
 window.vaultAccounts=[
   {id:'codex_design',driver:'codex',name:'工作账号 · Design',routeKey:'codex',t3InstanceId:'a1',hint:'de***@ex***.com',identity:'codex:1',fingerprint:'fp1',createdAt:1,updatedAt:1,localActive:true},
   {id:'codex_studio',driver:'codex',name:'Studio Alpha',routeKey:'codex',t3InstanceId:'',hint:'st***@ex***.com',identity:'codex:2',fingerprint:'fp2',createdAt:1,updatedAt:1,localActive:false},
   {id:'agy_main',driver:'antigravity',name:'Antigravity 主号',routeKey:'antigravity',t3InstanceId:'a4',hint:'ag***@gm***.com',identity:'agy:1',fingerprint:'fp3',createdAt:1,updatedAt:1,localActive:false}
 ];
 window.envState={config:{proxyMode:'front',frontProxy:'http://127.0.0.1:7897',codexPath:'',agyPath:'',t3Home:''},frontReachable:true,codexFound:true,codexResolved:'C:\\bin\\codex.exe',agyFound:true,agyResolved:'C:\\bin\\agy.exe',t3Found:true,t3Resolved:'C:\\Users\\demo\\.t3',curlFound:true,chromeFound:true,chromeResolved:'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',edgeFound:true,edgeResolved:'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe'};
 window.vaultEvents=[];
 const vaultPayload=()=>({
   revision:'v'+vaultAccounts.length,
   accounts:structuredClone(vaultAccounts),
   localCli:{
     codex:{present:true,fingerprint:'fp1',identity:'codex:1',hint:'de***@ex***.com',matchedAccountId:vaultAccounts.find(a=>a.driver==='codex'&&a.localActive)?.id||null,customAuthConfig:false},
     antigravity:{present:true,fingerprint:'fp3',identity:'agy:1',hint:'ag***@gm***.com',matchedAccountId:vaultAccounts.find(a=>a.driver==='antigravity'&&a.localActive)?.id||null,keyringSynced:true}
   }
 });
 window.calls=[];window.concurrent=0;window.peak=0;
 window.__TAURI_INTERNALS__={invoke:async (cmd, args)=>{
 if(cmd==='get_env_status')return structuredClone(envState);
 if(cmd==='save_env_config'){ envState.config=structuredClone(args.config); vaultEvents.push('env:'+args.config.proxyMode); return structuredClone(envState); }
 if(cmd==='vault_list')return vaultPayload();
 if(cmd==='vault_capture_existing'){ vaultEvents.push('capture'); return {imported:2,skipped:0,vault:vaultPayload()}; }
 if(cmd==='vault_switch_cli'){
   const target=vaultAccounts.find(a=>a.id===args.id);
   for(const a of vaultAccounts) if(a.driver===target.driver) a.localActive=a.id===args.id;
   vaultEvents.push('switch:'+args.id);
   return {...vaultPayload(),backupSaved:true,notice:''};
 }
 if(cmd==='vault_sync_to_t3'){
   const target=vaultAccounts.find(a=>a.id===args.id);
   target.t3InstanceId=args.targetInstanceId||target.id;
   if(!instances.some(x=>x.id===target.t3InstanceId)) instances.push({id:target.t3InstanceId,name:target.name,mode:'独立目录',driver:target.driver,proxy:'http://127.0.0.1:18083',enabled:true,protected:false});
   vaultEvents.push('sync:'+args.id);
   return vaultPayload();
 }
 if(cmd==='vault_remove_from_t3'){
   const target=vaultAccounts.find(a=>a.id===args.id);
   if(target) target.t3InstanceId='';
   const idx=instances.findIndex(x=>x.id===args.t3InstanceId);
   if(idx>=0) instances.splice(idx,1);
   vaultEvents.push('rmt3:'+args.t3InstanceId);
   return vaultPayload();
 }
 if(cmd==='vault_delete_account'){
   const idx=vaultAccounts.findIndex(a=>a.id===args.id);
   if(idx>=0) vaultAccounts.splice(idx,1);
   vaultEvents.push('del:'+args.id);
   return vaultPayload();
 }
 if(cmd==='vault_import_credential_file'){
   vaultAccounts.push({id:'codex_new',driver:args.driver,name:args.name,routeKey:args.routeKey||'',t3InstanceId:'',hint:'ne***@ex***.com',identity:'codex:new',fingerprint:'fpnew',createdAt:2,updatedAt:2,localActive:false});
   vaultEvents.push('addfile:'+args.name);
   return vaultPayload();
 }
 if(cmd==='vault_import_credential_files'){
   args.filePaths.forEach((fp,i)=>{
     vaultAccounts.push({id:'batch_'+i,driver:args.driver,name:'批量导入 '+(i+1),routeKey:args.routeKey||'',t3InstanceId:'',hint:'ba***@ex***.com',identity:'batch:'+i,fingerprint:'fpb'+i,createdAt:2,updatedAt:2,localActive:false});
   });
   vaultEvents.push('addfiles:'+args.filePaths.length);
   return {...vaultPayload(),importedIds:args.filePaths.map((_,i)=>'batch_'+i),fileCount:args.filePaths.length,skippedCount:0,failedFiles:[]};
 }
 if(cmd==='vault_pick_files')return ['C:\\temp\\cpa1.json','C:\\temp\\cpa2.json'];
 if(cmd==='vault_login_start'){
   window.loginPollCount=0;
   vaultEvents.push('loginstart:'+args.driver+':'+args.browserMode+':'+args.routeKey);
   return {sessionId:'sess-1',status:'waiting',authUrl:'https://accounts.google.com/o/oauth2/auth?mock=1',needsCode:args.driver==='antigravity',browserMode:args.browserMode,proxyAddress:args.routeKey?'http://127.0.0.1:18082':''};
 }
 if(cmd==='vault_login_submit_code'){
   vaultEvents.push('logincode:'+args.code);
   window.loginCodeDone=true;
   return null;
 }
 if(cmd==='vault_login_poll'){
   window.loginPollCount=(window.loginPollCount||0)+1;
   if(window.loginCodeDone){
     window.loginCodeDone=false;
     vaultAccounts.push({id:'agy_iso',driver:'antigravity',name:'隔离登录号',routeKey:'antigravity',t3InstanceId:'',hint:'is***@gm***.com',identity:'agy:iso',fingerprint:'fpiso',createdAt:4,updatedAt:4,localActive:false});
     return {status:'completed',vault:vaultPayload()};
   }
   return {status:'waiting',needsCode:true,authUrl:'https://accounts.google.com/o/oauth2/auth?mock=1'};
 }
 if(cmd==='vault_login_cancel'){ vaultEvents.push('logincancel:'+args.sessionId); return null; }
 if(cmd==='vault_batch_set_route'){
   let updated=0, syncedT3=0;
   for(const a of vaultAccounts){
     if(args.ids.includes(a.id)){
       a.routeKey=args.routeKey;
       updated++;
       if(args.syncT3 && a.t3InstanceId) syncedT3++;
     }
   }
   vaultEvents.push('broute:'+args.routeKey+':'+updated+':'+syncedT3);
   return {vault:vaultPayload(),updatedCount:updated,syncedT3,skippedT3:0,warning:''};
 }
 if(cmd==='vault_batch_sync_to_t3'){
   let synced=0;
   for(const a of vaultAccounts){
     if(args.ids.includes(a.id)){
       a.t3InstanceId=a.t3InstanceId||a.id;
       synced++;
     }
   }
   vaultEvents.push('bsync:'+synced);
   return {vault:vaultPayload(),syncedCount:synced,failed:[]};
 }
 if(cmd==='vault_batch_delete'){
   let deleted=0;
   if(args.mode==='delete'){
     for(let i=vaultAccounts.length-1;i>=0;i--){
       if(args.ids.includes(vaultAccounts[i].id)){ vaultAccounts.splice(i,1); deleted++; }
     }
   }
   vaultEvents.push('bdel:'+args.mode+':'+deleted);
   return {vault:vaultPayload(),deletedCount:deleted,removedT3:0,skippedDefault:0,warning:''};
 }
 if(cmd==='vault_export_bundle'){
   vaultEvents.push('export:'+args.includeRoutes+':'+args.accountIds.length);
   return {path:args.outputPath,accountCount:args.accountIds.length,routeCount:args.includeRoutes?2:0,disabledT3Count:0};
 }
 if(cmd==='vault_export_external'){
   vaultEvents.push('export_ext:'+args.format+':'+args.accountIds.length);
   return {format:args.format,path:args.outputPath,exportedCount:args.accountIds.length,skippedCount:0,files:['codex-demo.json'],disabledT3Count:0};
 }
 if(cmd==='vault_pick_folder')return 'C:/temp/cpa-auths';
 if(cmd==='vault_inspect_bundle'){
   return {exportedAt:1734150000,accounts:[{id:'codex_imp',driver:'codex',name:'新电脑 Codex',routeKey:'codex',hint:'im***@ex***.com',conflict:'none',existingId:'',existingName:''}],routes:[{key:'codex',mappedKey:'extra-18084',localPort:18084,host:'198.51.100.77',port:443,conflict:'port_taken'}]};
 }
 if(cmd==='vault_import_bundle'){
   vaultAccounts.push({id:'codex_imp',driver:'codex',name:'新电脑 Codex',routeKey:args.importRoutes?'extra-18084':'',t3InstanceId:'',hint:'im***@ex***.com',identity:'codex:imp',fingerprint:'fpimp',createdAt:3,updatedAt:3,localActive:false});
   vaultEvents.push('import:'+args.importRoutes+':'+args.conflictMode);
   return {importedAccounts:['codex_imp'],skippedAccounts:[],importedRoutes:args.importRoutes?1:0,syncedT3:0,syncWarning:'',vault:vaultPayload()};
 }
 if(cmd==='vault_pick_file')return 'C:\\temp\\sample.t3pack';
 if(cmd==='vault_undo_t3')return 'codex_studio';
 if(cmd==='test_gpt'){
   testRuns.push(args);
   await new Promise(done=>setTimeout(done,250));
   if(testRuns.length===2)throw 'GPT-6.3 Astra 拒绝了 disabled 参数。仅确认参数不兼容，无法判断账号是否降级。';
   return {correct:[true,true,false,true],seconds:12};
 }
 if(cmd==='static_routes'){
   const {action, key, label, username, password}=args.request;
   window.routeLabels=window.routeLabels||{};
   if(action==='save'){
     if(key && !username && !password){
       window.routeLabels[key]=label||'';
       vaultEvents.push('rlabel:'+key+':'+(label||''));
     } else {
       throw '启动或双站验证失败，未保存新线路';
     }
   }
   const items=['antigravity','codex'].map((k,i)=>{
     const host=i?'198.51.100.23':'203.0.113.18';
     return {key:k,label:window.routeLabels[k]||'',host,local:18082+i,port:443,results:action==='verify'?[host,window.fail?null:host]:[]}
   });
   return {items,front:true,running:true,revision:'1',warning:''}
 }
 if(cmd==='save_proxy'){ window.bound=args.raw;return; }
 if(cmd==='read_usage'){
   const mock=async()=>{
   const i=Number(args.id.slice(1));
   calls.push(i);
   peak=Math.max(peak,++concurrent);
   const n=calls.filter(x=>x===i).length;
   await new Promise(done=>setTimeout(done,n===2 && i===2?500:40));
   concurrent--;
   if(i===0)throw '请检查 Codex 登录状态';
   if(i===1 && n===2)return [];
   const after=minutes=>String(Math.floor(Date.now()/1000)+60*minutes);
   const iso=minutes=>new Date(Date.now()+60000*minutes).toISOString();
   const values=(group,a,b,short,long)=>[{group,period:'5h',left:a,reset:short},{group,period:'周',left:b,reset:long}];
   if(i===5)return values("Gemini",55,66,iso(123),iso(3000));
   if(i===4)return [...values('Gemini',99,73,iso(272),iso(3510)),...values('Claude/GPT',100,92,null,iso(1320))];
   if(i===2 && n===2)return values('Codex',1,1,after(-1),after(-1));
   return values('Codex',[0,87,24,0][i],[0,59,42,8][i],after(i*64+48),after(i*1970));
   };
   return {windows:await mock(),local:args.id==='a4' && instances.length===5};
 }
 if(cmd==='catalog' && window.unreadable)throw '无法读取配置';
 if(cmd==='catalog')return {instances:structuredClone(instances),revision:JSON.stringify(instances)};
 if(cmd==='test_proxy')throw 'Clash 前置端口 7897 不可达，请先启动 Clash 并确认端口。';
 throw Error(cmd)}};""")
    url = f"http://127.0.0.1:{server.server_port}"
    p.goto(url)
    L = p.locator

    def snap(name):
        p.mouse.move(0, 0)
        p.screenshot(path=f"release/{name}.png")

    L("article").first.wait_for()
    assert L(".poster b").all_text_contents() == ["04", "01", "05"]

    def quotas_ready():
        L(".refresh-usage:enabled").nth(4).wait_for()
        assert L(".meter").count() == 10
        assert L(".meter.low strong").all_text_contents() == ["0%", "8%"]
        assert L(".meter.mid strong").inner_text() == "24%"
        assert L(".quota-error").inner_text() == "请检查 Codex 登录状态"
        assert L(".antigravity .quota-line > b").all_text_contents() == [
            "Gemini",
            "Claude/GPT",
        ]
        assert L(".antigravity .meter span").nth(2).inner_text() == "—"
        assert L(".meter").first.evaluate("e=>e.title.includes('重置')")
        assert L(".workspace").evaluate("el=>el.scrollWidth<=el.clientWidth")
        assert L(".directory").evaluate(
            "el=>[...el.querySelectorAll('.meter, .meter b, .quota-line>b, .row')].every(e=>e.scrollWidth<=e.clientWidth)"
        )

    quotas_ready()
    assert L("nav button").count() == 3
    assert L(".net small").first.inner_text() == "已验证 · 18083"
    assert L(".local-usage").count() == 1
    snap("accounts")
    assert L(".gpt-action").count() == 4 and L("article.antigravity .gpt-action").count() == 0
    L(".gpt-action").nth(1).click()
    assert p.evaluate("testRuns.length===0")
    p.get_by_text("开始测试").click()
    assert L(".gpt-dialog .primary").is_disabled()
    L(".gpt-banner strong").wait_for()
    assert L(".gpt-banner strong").inner_text() == "3/4"
    assert L(".gpt-questions .wrong").count() == 1
    assert p.evaluate(
        "testRuns[0].id==='a1' && testRuns[0].proxy===mockInstances[1].proxy && "
        "testRuns[0].routeRevision==='1' && testRuns[0].revision===JSON.stringify(mockInstances)"
    )
    snap("gpt")
    p.get_by_text("再测一次").click()
    L(".gpt-dialog .warning").wait_for()
    assert "disabled" in L(".gpt-dialog .warning").inner_text()
    assert L(".gpt-banner strong").count() == 0
    L(".gpt-dialog header button").click()
    assert p.evaluate("calls.length===5 && peak===2")
    L(".refresh-usage").nth(1).click()
    p.get_by_text("服务未提供额度").wait_for()
    assert p.evaluate("calls.length===6 && calls[5]===1")
    L(".refresh-usage").nth(2).click()
    assert L(".refresh-usage").nth(2).is_disabled()
    L(".topbar .actions button").last.click()
    quotas_ready()
    p.wait_for_timeout(550)
    quotas_ready()
    assert p.evaluate("calls.length===12 && peak===2")
    L(".p1").click()
    assert L("article").count() == 1
    L(".p1").click()
    L("input[type=search]").fill("Studio")
    assert L("article").count() == 1
    L(".eye").click()
    assert L("article").count() == 5 and "Studio" not in L("body").inner_text()
    L(".eye").click()
    L(".poster.p2").click()
    assert (
        "AGY 分流 18082" in L(".route-cards").inner_text()
        and "Codex 分流 18083" in L(".route-cards").inner_text()
    )
    assert L(".route-card b + small").all_text_contents() == ["1 个实例", "4 个实例"]
    p.get_by_text("验证出口 IP").click()
    assert p.get_by_text("双站验证通过").count() == 2
    snap("network")
    L(".route-card button").first.click()
    assert L("input[name=label]").input_value() == ""
    assert L("input[name=host]").input_value() == "203.0.113.18"
    assert L("input[name=password]").input_value() == ""
    snap("static")
    # Rename-only without credentials succeeds immediately
    L("input[name=label]").fill("日本住宅-01")
    p.get_by_text("保存名称").click()
    L(".dialog").wait_for(state="hidden")
    assert "日本住宅-01 · 18082" in L(".route-cards").inner_text()
    # Restore default name & test credential save error path
    L(".route-card button").first.click()
    L("input[name=label]").fill("")
    p.get_by_text("保存名称").click()
    L(".dialog").wait_for(state="hidden")
    L(".route-card button").first.click()
    L("input[name=username]").fill("sample")
    L("input[name=password]").fill("sample")
    p.get_by_text("验证并保存").click()
    assert "未保存" in L(".dialog .warning").inner_text()
    L(".dialog header button").click()
    # Verify hovering 2nd/3rd buttons in .route banner never shifts 环境设置 button
    env_btn = L(".route").get_by_role("button", name="环境设置", exact=True)
    env_x_before = env_btn.bounding_box()["x"]
    L(".route").get_by_text("添加线路", exact=False).hover()
    assert abs(env_btn.bounding_box()["x"] - env_x_before) < 1
    L(".route").get_by_text("验证出口 IP", exact=False).hover()
    assert abs(env_btn.bounding_box()["x"] - env_x_before) < 1
    p.get_by_text("添加线路", exact=False).click()
    assert L("input[name=label]").input_value() == ""
    assert L("input[name=host]").input_value() == ""
    # Verify Escape key closes idle modal cleanly
    p.keyboard.press("Escape")
    L(".dialog").wait_for(state="hidden")
    # Test Environment Diagnostics & Proxy Mode modal
    L(".route").get_by_role("button", name="环境设置", exact=True).click()
    L(".dialog").get_by_role("button", name="直连静态 SOCKS5（无需 Clash）", exact=True).click()
    L(".dialog").get_by_role("button", name="保存环境配置", exact=True).click()
    L(".dialog").wait_for(state="hidden")
    assert p.evaluate("vaultEvents.includes('env:direct')")
    # Restore front mode for remaining network checks
    L(".route").get_by_role("button", name="环境设置", exact=True).click()
    L(".dialog").get_by_role("button", name="经前置代理链式转发（Clash）", exact=True).click()
    L(".dialog").get_by_role("button", name="保存环境配置", exact=True).click()
    L(".dialog").wait_for(state="hidden")
    L("article .action").nth(1).click()
    assert L(".dialog select").input_value() == "codex"
    snap("dialog")
    L(".dialog").get_by_text("检查两个端口").click()
    assert "7897" in L(".dialog .warning").inner_text()
    L(".dialog select").select_option("antigravity")
    assert L(".dialog input").input_value() == "http://127.0.0.1:18082"
    p.evaluate("window.fail=true")
    p.get_by_text("保存配置").click()
    assert "未修改绑定" in L(".dialog .warning").inner_text()
    assert not p.evaluate("window.bound")
    p.evaluate("window.fail=false")
    p.get_by_text("保存配置").click()
    L(".dialog").wait_for(state="hidden")
    assert p.evaluate("window.bound") == "http://127.0.0.1:18082"
    p.set_viewport_size({"width": 920, "height": 650})
    assert L(".workspace").evaluate("e=>e.scrollWidth<=e.clientWidth")
    L("nav button").first.click()
    quotas_ready()
    snap("small")
    L("article .action").first.click()
    assert L(".dialog select").input_value() == "codex"
    L(".dialog header button").click()
    p.evaluate("window.fail=true; window.before=calls.length")
    L(".topbar .actions button").last.click()
    L("[role=alert]").wait_for()
    assert L(".unhealthy").count() == 5 and L(".meter").count() == 0
    assert L(".gpt-action:enabled").count() == 0
    assert p.evaluate("calls.length===before")
    snap("warning")
    p.evaluate(
        """window.fail=false; mockInstances.push({...mockInstances[4],id:"a5",name:"AGY Studio",proxy:"http://127.0.0.1:18083"})"""
    )
    L("article").nth(5).wait_for(timeout=19500)
    L(".refresh-usage:enabled").nth(5).wait_for()
    assert L(".local-usage").count() == 0
    assert L(".antigravity .net span").all_text_contents() == [
        "203.0.113.18",
        "198.51.100.23",
    ]
    assert L("article.antigravity").count() == 2
    assert L("article.antigravity").last.locator(".meter strong").all_text_contents() == [
        "55%",
        "66%",
    ]
    L(".p1").click()
    assert L("article").count() == 2
    snap("multi")
    L(".p1").click()
    p.evaluate("""window.before=calls.length;
        mockInstances[0].bypass=true;
        mockInstances[1].proxy='http://127.0.0.1:18080';
        mockInstances[2].proxy='socks5://127.0.0.1:1080';
        mockInstances[3].proxy=null;""")
    L(".topbar .actions button").last.click()
    L(".refresh-usage:enabled").nth(1).wait_for()
    assert L(".unhealthy small").all_text_contents() == [
        "存在代理例外", "旧桥接可能回退", "自定义 · 未验证", "未绑定代理"
    ]
    assert p.evaluate("calls.slice(before)") == [4, 5]
    p.evaluate("window.unreadable=true; window.before=calls.length")
    L(".topbar .actions button").last.click()
    L("[role=alert]").wait_for()
    assert "无法同步" in L("[role=alert]").inner_text()
    assert L("article .action:enabled").count() == 0
    assert L(".meter").count() == 0 and p.evaluate("calls.length===before")
    p.evaluate("window.unreadable=false")
    L(".topbar .actions button").last.click()
    L(".refresh-usage:enabled").nth(1).wait_for()
    assert L(".meter").count() == 6

    # Verify new Accounts tab (vault, local CLI switch, T3 add/remove, export/import)
    p.set_viewport_size({"width": 1100, "height": 750})
    L("nav button").nth(2).click()
    L(".vault-list article").first.wait_for()
    assert L(".vault-list article").count() == 3
    assert L(".workspace").evaluate("el=>el.scrollWidth<=el.clientWidth")
    snap("vault")
    # Switch local AGY CLI
    L(".vault-list article.antigravity .cli-btn").click()
    L(".notice").wait_for()
    assert p.evaluate("vaultEvents.includes('switch:agy_main')")
    # Sync Studio Alpha into T3 then remove only from T3
    L(".vault-list article").nth(1).get_by_role("button", name="加入 T3", exact=True).click()
    L(".notice").wait_for()
    assert p.evaluate("vaultEvents.includes('sync:codex_studio')")
    L(".vault-list article").nth(1).locator(".danger-btn").click()
    L(".dialog").get_by_role("button", name="仅从 T3 移除", exact=True).click()
    L(".dialog").wait_for(state="hidden")
    assert p.evaluate("vaultEvents.includes('rmt3:codex_studio')")
    # Add account via credential file (single + multi-file)
    L(".vault-banner").get_by_role("button", name="新增账号", exact=True).click()
    L(".dialog").get_by_role("button", name="导入凭据文件", exact=True).click()
    L(".dialog input").nth(0).fill("测试导入号")
    L(".dialog input").nth(1).fill("C:\\temp\\auth.json")
    L(".dialog").get_by_role("button", name="验证并入库", exact=True).click()
    L(".dialog").wait_for(state="hidden")
    assert L(".vault-list article").count() == 4
    # Multi-file batch import via browse dialog
    L(".vault-banner").get_by_role("button", name="新增账号", exact=True).click()
    L(".dialog").get_by_role("button", name="导入凭据文件", exact=True).click()
    L(".dialog").get_by_role("button", name="浏览（可多选）", exact=True).click()
    assert "已选 2 个文件" in L(".dialog input").nth(1).input_value()
    L(".dialog").get_by_role("button", name="验证并入库", exact=True).click()
    L(".dialog").wait_for(state="hidden")
    assert p.evaluate("vaultEvents.includes('addfiles:2')")
    assert L(".vault-list article").count() == 6
    # Batch select all -> verify checkboxes visually checked -> batch set route
    L(".vault-list .titles input[type=checkbox]").click()
    L(".vault-batch-bar").wait_for()
    assert "已选 6 个账号" in L(".vault-batch-bar").inner_text()
    for i in range(6):
        assert L(".vault-list article").nth(i).locator("input[type=checkbox]").is_checked()
    L(".vault-batch-bar").get_by_role("button", name="批量设线路", exact=True).click()
    L(".dialog select").select_option("codex")
    L(".dialog").get_by_role("button", name="应用到所选账号", exact=True).click()
    L(".dialog").wait_for(state="hidden")
    assert p.evaluate("vaultEvents.some(e=>e.startsWith('broute:codex:6:'))")
    # Verify direct click, Shift-click, and keyboard Space all update DOM checked state properly
    chk3 = L(".vault-list article").nth(3).locator("input[type=checkbox]")
    chk4 = L(".vault-list article").nth(4).locator("input[type=checkbox]")
    chk5 = L(".vault-list article").nth(5).locator("input[type=checkbox]")
    chk4.click()
    assert chk4.is_checked()
    chk5.click(modifiers=["Shift"])
    assert chk4.is_checked() and chk5.is_checked()
    # Test Space key toggle on chk3 (on then off)
    chk3.focus()
    p.keyboard.press("Space")
    assert chk3.is_checked()
    p.keyboard.press("Space")
    assert not chk3.is_checked()
    assert "已选 2 个账号" in L(".vault-batch-bar").inner_text()
    L(".vault-batch-bar").get_by_role("button", name="批量删除", exact=True).click()
    L(".dialog").get_by_role("button", name="彻底删除 (2)", exact=True).click()
    L(".dialog").wait_for(state="hidden")
    assert p.evaluate("vaultEvents.includes('bdel:delete:2')")
    assert L(".vault-list article").count() == 4
    # Export bundle with optional route config toggled on
    L(".vault-banner").get_by_role("button", name="导出", exact=True).click()
    L(".dialog input[type=password]").nth(0).fill("secret123")
    L(".dialog input[type=password]").nth(1).fill("secret123")
    L(".dialog .file-row input").fill("C:\\temp\\out.t3pack")
    L(".dialog").get_by_role("button", name="加密导出", exact=True).click()
    L(".dialog").wait_for(state="hidden")
    assert p.evaluate("vaultEvents.includes('export:true:4')")
    # Export external CPA directory format (folder picker + plaintext warning, no passphrase)
    L(".vault-banner").get_by_role("button", name="导出", exact=True).click()
    L(".dialog select").nth(0).select_option("cpa")
    L(".dialog").get_by_role("button", name="选文件夹", exact=True).click()
    p.wait_for_function("document.querySelector('.dialog .file-row input')?.value === 'C:/temp/cpa-auths'")
    L(".dialog").get_by_role("button", name="导出 CPA 文件", exact=True).click()
    L(".dialog").wait_for(state="hidden")
    assert p.evaluate("vaultEvents.includes('export_ext:cpa:4')")
    # Import bundle with preview & route remapping
    L(".vault-banner").get_by_role("button", name="导入", exact=True).click()
    L(".dialog .file-row input").fill("C:\\temp\\out.t3pack")
    L(".dialog input[type=password]").fill("secret123")
    L(".dialog").get_by_role("button", name="解密并预览", exact=True).click()
    L(".dialog").get_by_text("重映射到 18084").wait_for()
    L(".dialog").get_by_role("button", name="确认导入", exact=True).click()
    L(".dialog").wait_for(state="hidden")
    assert p.evaluate("vaultEvents.includes('import:true:skip')")
    assert L(".vault-list article").count() == 5
    # Test isolated browser login flow (AGY with Edge + static route + code submission)
    L(".vault-banner").get_by_role("button", name="新增账号", exact=True).click()
    L(".dialog select").nth(0).select_option("antigravity")
    L(".dialog input").nth(0).fill("隔离登录号")
    L(".dialog select").nth(1).select_option("antigravity")
    L(".dialog select").nth(2).select_option("edge")
    L(".dialog").get_by_role("button", name="用独立 Edge 登录", exact=True).click()
    L(".login-session-head").wait_for()
    assert "18082" in L(".login-session-head").inner_text()
    L(".login-code-box input").fill("mock-auth-code-123")
    L(".login-code-box").get_by_role("button", name="提交授权码", exact=True).click()
    L(".dialog").wait_for(state="hidden")
    assert p.evaluate("vaultEvents.includes('loginstart:antigravity:edge:antigravity') && vaultEvents.includes('logincode:mock-auth-code-123')")
    assert L(".vault-list article").count() == 6
    # Verify 920x650 viewport has no horizontal overflow AND no row wrapping on Accounts tab
    p.set_viewport_size({"width": 920, "height": 650})
    assert L(".workspace").evaluate("el=>el.scrollWidth<=el.clientWidth")
    for i in range(L(".vault-list article").count()):
        row_box = L(".vault-list article").nth(i).bounding_box()
        chk_box = L(".vault-list article").nth(i).locator(".row-check").bounding_box()
        act_box = L(".vault-list article").nth(i).locator(".vault-row-actions").bounding_box()
        assert row_box["height"] < 72, f"Row {i} wrapped vertically at 920px: {row_box}"
        assert abs((chk_box["y"] + chk_box["height"] / 2) - (act_box["y"] + act_box["height"] / 2)) < 12, (
            f"Row {i} controls misaligned at 920px: chk={chk_box} act={act_box}"
        )

    assert not errors, errors
    assert p.evaluate("testRuns.length===2")
    print(
        "PASS quota, partial data, auth error, refresh, stale responses, concurrency, UI navigation, filter, search, mask, network, port failure, exit failure, multi-instance synchronization, dialog, sizing, accounts vault, CLI switch, T3 sync, export/import"
    )
    b.close()
server.shutdown()
