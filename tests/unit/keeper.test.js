'use strict';

const {test} = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const fs = require('node:fs');
const path = require('node:path');
const worker = fs.readFileSync(path.resolve(__dirname, '../../web/session/keeper-worker.js'), 'utf8');
const origin = 'https://example.test';
const url = origin + '/login';
const sender = {id:'hutr', url:'chrome-extension://hutr/popup.html'};

class Field {
    constructor(type, autocomplete = '') {
        this.type = type;
        this.autocomplete = autocomplete;
        this.events = [];
        this.form = null;
    }
    get value() { throw Error('Must never read an existing field'); }
    set value(text) { this.written = text; }
    closest() { return false; }
    matches() { return false; }
    checkVisibility() { return !this.hidden; }
    getBoundingClientRect() { return {width:120, height:25}; }
    dispatchEvent(e) { this.events.push(e.type); }
}

function page(inputs) {
    const window = {isSecureContext:true};
    window.top = window;
    const context = {
        window, location:new URL(url), document:{visibilityState:'visible', querySelectorAll:() => inputs},
        Event, URL, crypto, HTMLInputElement:Field, AbortSignal, atob, btoa, TextDecoder, TextEncoder,
        setTimeout:fn => setImmediate(fn),
        chrome:{
            runtime:{id:sender.id, getURL:p => 'chrome-extension://hutr/' + p,
                onMessage:{addListener:fn => context.listener = fn}},
            tabs:{query:async () => [{url,id:3}], get:async () => ({active:true,url})},
            scripting:{executeScript:async ({func,args}) => [{frameId:0, documentId:'original', result:func(...args)}]}
        }
    };
    vm.runInNewContext(worker, context);
    return context;
}

test('detects single and two-step sign-ins without reading values', () => {
    const user = new Field('email');
    const pass = new Field('password','current-password');
    for (const [inputs,kind] of [[[user,pass],'login'],[[user],'username'],[[pass],'password']]) {
        const ctx = page(inputs);
        assert.equal(ctx.keeperForm(origin,'ticket',null),kind);
        assert.equal(ctx.keeperForm(origin,'ticket',['demo','sample']),kind);
        for (const input of inputs) assert.deepEqual(input.events.slice(-2),['input','change']);
        assert.equal(ctx.keeperForm(origin,'ticket',['demo','sample']),'none');
    }
    assert.equal(user.written,'demo');
    assert.equal(pass.written,'sample');
});

test('refuses ambiguous, hidden, OTP, registration and cross-origin forms', () => {
    const other = new Field('password');
    other.form = {action:'https://other.test',elements:[]};
    for (const inputs of [
        [other], [new Field('password'),new Field('password')],
        [Object.assign(new Field('password'),{hidden:true})],
        [new Field('text','one-time-code')], [new Field('password','new-password')]
    ]) assert.equal(page(inputs).keeperForm(origin,'ticket',null),'none');
});

test('rechecks the document, origin, visibility and input identities', () => {
    const inputs = [new Field('password')];
    const ctx = page(inputs);
    assert.equal(ctx.keeperForm(origin,'ticket',null),'password');
    assert.equal(ctx.keeperForm('https://other.test','ticket',['','sample']),'none');
    ctx.document.visibilityState = 'hidden';
    assert.equal(ctx.keeperForm(origin,'ticket',['','sample']),'none');
    ctx.document.visibilityState = 'visible';
    inputs[0] = new Field('password');
    assert.equal(ctx.keeperForm(origin,'ticket',['','sample']),'none');
    assert.equal(inputs[0].written, undefined);
});

test('messages come only from the toolbar, navigation cancels the request', async () => {
    const ctx = page([new Field('password')]);
    const inspect = {type:'keeper',action:'inspect'};
    for (const from of [{...sender,tab:{}},{...sender,id:'other'},{...sender,url}]) {
        assert.equal(ctx.listener(inspect,from,() => assert.fail()),undefined);
    }
    const result = await new Promise(resolve => ctx.listener(inspect,sender,resolve));
    assert.deepEqual(Object.keys(result).sort(),['documentId','fields','origin']);
    let connection = false;
    ctx.fetch = () => { connection = true; throw Error(); };
    const res = await new Promise(resolve => ctx.listener({...inspect,...result,documentId:'changed',action:'fill'},sender,resolve));
    assert.ok(res.error);
    assert.equal(connection,false);
    ctx.chrome.tabs.get = async () => ({active:false,url});
    await ctx.keeperFinish({},await ctx.keeperInspect());
    assert.equal(connection,false);
});

test('only an authenticated reply can fill the approved document', async () => {
    const pass = new Field('password');
    const ctx = page([pass]);
    const request = await ctx.keeperInspect();
    const key = await crypto.subtle.generateKey({name:'AES-GCM',length:256}, false, ['encrypt','decrypt']);
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const additionalData = new TextEncoder().encode(request.id + '|' + origin);
    const data = await crypto.subtle.encrypt({name:'AES-GCM',iv,additionalData},key,new TextEncoder().encode('["","sample"]'));
    ctx.fetch = async () => ({ok:true,json:async () => ({iv:Buffer.from(iv).toString('base64'),data:Buffer.from(data).toString('base64')})});
    const config = {host:'127.0.0.1:1234',auth:'test',key};
    await assert.rejects(ctx.keeperFinish(config,{...request,id:'wrong'}));
    assert.equal(pass.written,undefined);
    const run = ctx.chrome.scripting.executeScript;
    ctx.chrome.scripting.executeScript = script => {
        assert.equal(script.target.tabId,3);
        assert.equal(script.target.documentIds[0],'original');
        return run(script);
    };
    await ctx.keeperFinish(config,request);
    assert.equal(pass.written,'sample');
});

test('switching tabs cancels only the corresponding approval', async () => {
    const ctx = page([new Field('password')]);
    const request = await ctx.keeperInspect();
    const calls = [];
    ctx.chrome.tabs.get = async () => ({active:false,url});
    ctx.fetch = async (target, options) => {
        calls.push([target,JSON.parse(options.body)]);
        return {ok:true};
    };
    await ctx.keeperAwaitApproval({host:'127.0.0.1:1234',auth:'test'},request);
    assert.deepEqual(calls,[['http://127.0.0.1:1234/cancel',request.id]]);
});
