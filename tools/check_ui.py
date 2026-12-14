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
 window.calls=[];window.concurrent=0;window.peak=0;
 window.__TAURI_INTERNALS__={invoke:async (cmd, args)=>{
 if(cmd==='test_gpt'){
   testRuns.push(args);
   await new Promise(done=>setTimeout(done,250));
   if(testRuns.length===2)throw 'GPT-6.3 Astra 拒绝了 disabled 参数。仅确认参数不兼容，无法判断账号是否降级。';
   return {correct:[true,true,false,true],seconds:12};
 }
 if(cmd==='static_routes'){
   const {action}=args.request;
   const items=['antigravity','codex'].map((key,i)=>{
     const host=i?'198.51.100.23':'203.0.113.18';
     return {key,host,local:18082+i,port:443,results:action==='verify'?[host,window.fail?null:host]:[]}
   });
   if(action==='save') throw '启动或双站验证失败，未保存新线路';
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
    assert L("nav button").count() == 2
    assert "切换" not in L("body").inner_text()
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
    assert L("input[name=host]").input_value() == "203.0.113.18"
    assert L("input[name=password]").input_value() == ""
    snap("static")
    L("input[name=username]").fill("sample")
    L("input[name=password]").fill("sample")
    p.get_by_text("验证并保存").click()
    assert "未保存" in L(".dialog .warning").inner_text()
    L(".dialog header button").click()
    p.get_by_text("添加线路", exact=False).click()
    assert L("input[name=host]").input_value() == ""
    L(".dialog header button").click()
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
    assert not errors, errors
    assert p.evaluate("testRuns.length===2")
    print(
        "PASS quota, partial data, auth error, refresh, stale responses, concurrency, UI navigation, filter, search, mask, network, port failure, exit failure, multi-instance synchronization, dialog, sizing"
    )
    b.close()
server.shutdown()
