'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const fs = require('node:fs');
const path = require('node:path');
const source = fs.readFileSync(path.resolve(__dirname, '../../web/session/session.js'), 'utf8');

async function run({granted = true, groups = [], pinned = false, groupId = -1} = {}) {
    const calls = [];
    const elements = {'agent-group-title':{value:'Research'}, 'agent-group-status':{}, profile:{}, provider:{}};
    const env = {
        fetch:async () => ({ok:true, json:async () => ({})}),
        chrome:{
            runtime:{getURL:name => name},
            permissions:{request:async opt => {calls.push(opt); return granted;}},
            tabs:{
                query:async filter => {calls.push(filter); return [{id:15, windowId:9, pinned, groupId}, {id:25, windowId:9, groupId:-1}];},
                group:async args => {calls.push(args);return 12;}
            },
            tabGroups:{
                query:async query => {calls.push(query);return groups;},
                update:async (id,args) => {calls.push({id,...args});}
            }
        },
        document:{
            getElementById:id=>elements[id],
            querySelector:()=>null,
            querySelectorAll:()=>[]
        }
    };
    await vm.runInNewContext(source, env);
    await env.groupAgentTabs();
    return JSON.parse(JSON.stringify(calls));
}

test('group only highlighted tabs in this window',async()=>{
    assert.deepEqual(await run(),[
        {permissions:['tabGroups']},{highlighted:true,currentWindow:true},{windowId:9,title:'Research'},
        {tabIds:[15,25]}, {id:12,title:'Research',color:'purple',collapsed:false}
    ]);
    assert.deepEqual((await run({groups:[{id:7}]})).at(-1),{groupId:7,tabIds:[15,25]});
});

test('do not regroup pinned, grouped or ambiguous tabs or ignore a denied permission',async()=>{
    assert.equal((await run({granted:false})).length,1);
    assert.equal((await run({pinned:true})).length,2);
    assert.equal((await run({groupId:10})).length,2);
    assert.equal((await run({groups:[{id:5},{id:6}]})).length,3);
});
