'use strict';

const fs = require('node:fs');
const http = require('node:http');
const https = require('node:https');
const {randomBytes, createHash, X509Certificate, createCipheriv} = require('node:crypto');
const {spawn,execFileSync} = require('node:child_process');
const path = require('node:path');
const assert = require('node:assert/strict');
const {once} = require('node:events');

async function smoke() {
    const binary = path.resolve(process.argv[2]);
    assert(fs.statSync(binary).isFile());
    const dir = fs.mkdtempSync(path.resolve('target/keeper-smoke-'));
    const ext = path.join(dir,'extension');
    const source = fs.readFileSync('src/chromium_prefs.rs','utf8');
    const key = source.match(/SESSION_EXTENSION_KEY: &str = "([^"]+)"/)[1];
    const id = source.match(/SESSION_EXTENSION_ID: &str = "([^"]+)"/)[1];
    const token = randomBytes(32);
    const auth = 'Bearer ' + createHash('sha256').update(token).digest('base64');
    const server = http.createServer();
    let child, timeout, site;
    try {
        execFileSync('openssl',['req','-x509','-newkey','rsa:2048','-nodes','-days','1',
            '-subj','/CN=127.0.0.1','-addext','subjectAltName=IP:127.0.0.1','-keyout','local.key','-out','local.pem'],
            {cwd:dir,windowsHide:true,stdio:'pipe'});
        const cert = fs.readFileSync(path.join(dir,'local.pem'));
        const pin = createHash('sha256').update(new X509Certificate(cert).publicKey.export({type:'spki',format:'der'})).digest('base64');
        site = https.createServer({cert,key:fs.readFileSync(path.join(dir,'local.key'))},(req,res) => {
            res.writeHead(200,{'Content-Type':'text/html'}).end(`<!doctype html>
                <form method="post"><input autocomplete="username"><input type="password" autocomplete="current-password"></form>
                <script>
                document.querySelector('form').onsubmit = e => {e.preventDefault();document.body.dataset.submitted='yes'};
                document.addEventListener('change',() => {
                    const [user,pass] = document.querySelectorAll('input');
                    if (user.value === 'demo' && pass.value === 'fake-value') document.body.dataset.filled='yes';
                });
                </script>`);
        });
        site.listen(0,'127.0.0.1');
        await once(site,'listening');
        const origin = 'https://127.0.0.1:' + site.address().port;
        server.listen(0,'127.0.0.1');
        await once(server,'listening');
        const host = '127.0.0.1:' + server.address().port;
        fs.cpSync('web/session',ext,{recursive:true});
        const json = (file,data) => fs.writeFileSync(path.join(ext,file),JSON.stringify(data));
        json('manifest.json',{manifest_version:3, name:'Hutr KeePass local fixture', version:'1.0', key,
            action:{default_popup:'popup.html'},background:{service_worker:'badge.js'},
            permissions:['search','activeTab','scripting'],host_permissions:['http://127.0.0.1/*','https://127.0.0.1/*']});
        json('profile.json',{profile:'Demo',provider:'Demo',bookmarks:[]});
        json('keeper.json',{host,key:token.toString('base64')});
        fs.appendFileSync(path.join(ext,'badge.js'),'\nchrome.runtime.onInstalled.addListener(() => chrome.tabs.create({url:chrome.runtime.getURL("popup.html")}));\n');
        fs.appendFileSync(path.join(ext,'badge.js'), '(' + (function(localSite) {
            chrome.runtime.onMessage.addListener(async m => {
                if (m.type !== 'probe') return;
                const config = await keeperConnect();
                await keeperPost(config,'probe',m.state);
                const tab = await chrome.tabs.create({url:localSite,active:true});
                for (let i=0;i<60;i++) {
                    await new Promise(resolve => setTimeout(resolve,100));
                    const current = await chrome.tabs.get(tab.id);
                    if (current.status === 'complete' && current.url === localSite + '/') break;
                }
                const page = await keeperInspect();
                if (page.origin !== localSite || page.tabId !== tab.id) throw Error();
                const {id,origin,fields} = page;
                await keeperPost(config,'prompt',{id,origin,fields,action:'fill'});
                const ok = await keeperFinish(config,page);
                const [check] = await chrome.scripting.executeScript({target:{tabId:tab.id,documentIds:[page.documentId]},
                    func:() => document.body.dataset.filled === 'yes' && !document.body.dataset.submitted});
                await keeperPost(config,'verified',{ok,verified:check.result});
            });
        }).toString() + ')(' + JSON.stringify(origin) + ');');
        fs.appendFileSync(path.join(ext,'popup.html'),'<script defer src="shortcut.js"></script><script defer src="probe.js"></script>');
        const worker = fs.readFileSync(path.join(ext,'keeper-worker.js'),'utf8');
        fs.writeFileSync(path.join(ext,'shortcut.js'),worker.slice(worker.indexOf('function keeperShortcut'),worker.indexOf('async function keeperInspect')));
        fs.writeFileSync(path.join(ext,'probe.js'), '(' + (async function() {
            document.getElementById('keeper-tab').click();
            const field = document.createElement('input');
            field.style.cssText = 'position:fixed;top:15px;left:8px';
            document.body.append(field);
            globalThis.hutrSelectedForm = {ticket:'demo',password:field};
            const shortcut = keeperShortcut('demo');
            const key = document.documentElement.lastElementChild;
            const visible = key.tagName === 'SPAN' && key.getBoundingClientRect().width > 0;
            window.dispatchEvent(new Event('resize'));
            const dismissed = (await shortcut) === false && !key.isConnected;
            await chrome.runtime.sendMessage({type:'probe',state:{
                shortcut:visible && dismissed,
                visible: !document.getElementById('keeper-pane').hidden,
                selected:document.getElementById('keeper-tab').getAttribute('aria-selected'),
                scripts:typeof chrome.scripting?.executeScript,
                count:document.querySelectorAll('#keeper-pane button:disabled').length
            }});
        }).toString() + ')()');
        const result = new Promise((resolve,reject) => {
            let requestId;
            timeout = setTimeout(() => reject(Error('Chromium did not load the test extension')),20000);
            server.on('request', (req,res) => {
                let body = '';
                req.on('data', data => {body += data;});
                req.on('end',() => {
                    try {
                        assert.equal(req.method,'POST');
                        assert.equal(req.headers.host,host);
                        assert.equal(req.headers.origin,'chrome-extension://' + id);
                        assert(req.headers.authorization === auth);
                        const message = JSON.parse(body);
                        if (req.url === '/probe') {
                            assert.deepEqual(message,{visible:true,selected:'true',scripts:'function',count:4,shortcut:true});
                        } else if (req.url === '/prompt') {
                            assert.deepEqual(message,{origin,id:message.id,fields:'login',action:'fill'});
                            requestId = message.id;
                        } else if (req.url === '/result') {
                            assert(requestId && requestId === message);
                            const iv = randomBytes(12);
                            const cipher = createCipheriv('aes-256-gcm',token,iv);
                            cipher.setAAD(Buffer.from(requestId + '|' + origin));
                            const data = Buffer.concat([cipher.update('["demo","fake-value"]'),cipher.final(),cipher.getAuthTag()]);
                            res.writeHead(200).end(JSON.stringify({iv:iv.toString('base64'),data:data.toString('base64')}));
                            return;
                        } else {
                            assert.equal(req.url,'/verified');
                            assert.deepEqual(message,{ok:true,verified:true});
                            resolve();
                        }
                        res.writeHead(202).end();
                    } catch (e) {res.writeHead(400).end();reject(e);}
                });
            });
        });
        child = spawn(binary,['--headless=new','--disable-background-networking','--disable-sync','--no-first-run',
            '--ignore-certificate-errors-spki-list=' + pin,
            '--no-default-browser-check','--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
            '--user-data-dir=' + path.join(dir,'profile'),'--disable-extensions-except=' + ext,
            '--load-extension=' + ext,'about:blank'],{windowsHide:true,stdio:'ignore'});
        await Promise.race([result,once(child,'exit').then(() => { throw Error('Chromium exited early'); })]);
        console.log('Chromium verified the KeePass tab, shortcut, authenticated bridge and local HTTPS form without submission.');
    } finally {
        clearTimeout(timeout);
        server.close();
        site?.close();
        if (child?.pid && child.exitCode === null) {
            const exited = once(child,'exit');
            child.kill();
            await exited;
        }
        if (path.dirname(dir) === path.resolve('target') && path.basename(dir).startsWith('keeper-smoke-')) {
            fs.rmSync(dir,{recursive:true,force:true,maxRetries:10,retryDelay:200});
        }
    }
}

smoke().catch(error => {console.error(error); process.exitCode = 1;});
