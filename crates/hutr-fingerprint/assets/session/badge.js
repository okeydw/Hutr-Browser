'use strict';

async function updateBadge() {
    const {profile} = await (await fetch(chrome.runtime.getURL('profile.json'), {cache:'no-store'})).json();
    await chrome.action.setTitle({title:profile});
    await chrome.action.setBadgeBackgroundColor({color:'#6645cc'});
    await chrome.action.setBadgeText({text:Array.from(profile.trim()).slice(0, 4).join('').toUpperCase()});
}

chrome.runtime.onInstalled.addListener(updateBadge);
chrome.runtime.onStartup.addListener(updateBadge);
importScripts('keeper-worker.js');
