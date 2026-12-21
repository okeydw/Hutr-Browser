function hutrInspect(origin, mode, target) {
    'use strict';
    if (location.origin !== origin || document.visibilityState !== 'visible') return {error:'inactive'};
    const protectedField = el => el && (el.matches('input[type=password],input[type=file],[data-private]') ||
        /(?:password|one-time-code|cc-|webauthn)/i.test(el.autocomplete || ''));
    const visible = el => el.getClientRects().length && el.checkVisibility({opacityProperty:true,visibilityProperty:true});
    const frameDoc = el => {
        try {
            const doc = el.contentDocument;
            return doc && doc.defaultView.origin === origin ? doc : null;
        } catch { return null; }
    };
    const roots = [];
    let blocked = false;
    function inspect(root, path, depth) {
        if (depth > 12 || roots.length >= 100) { blocked = true; return; }
        roots.push({root,path});
        let i = 0;
        for (const el of root.querySelectorAll('*')) {
            if (protectedField(el) && visible(el)) { blocked = true; return; }
            if (el.shadowRoot && visible(el)) inspect(el.shadowRoot,path + '/shadow' + ++i,depth+1);
            if (el.localName === 'iframe' && visible(el)) {
                const child = frameDoc(el);
                if (child) inspect(child,path + '/frame' + ++i,depth+1);
            }
            if (blocked) return;
        }
    }
    inspect(document,'top',0);
    if (blocked) return {error:'protected'};
    const size = {width:innerWidth,height:innerHeight};
    const hint = text => String(text || '').replace(/\s+/g,' ').slice(0,120);
    const selector = 'button,a[href],input,select,textarea,summary,[contenteditable=true],[role],[tabindex],canvas,iframe';
    if (mode === 'snapshot' || mode === 'wait') {
        const refs = new Map(), elements = [], text = [];
        const prefix = Math.random().toString(36).slice(2);
        for (const {root,path} of roots) {
            if (root.body) text.push(root.body.innerText.slice(0,4000));
            for (const el of root.querySelectorAll(selector)) {
                if (elements.length >= 250) break;
                if (!visible(el) || el.closest('[hidden],[inert],[aria-hidden=true]')) continue;
                const ref = prefix + '-' + elements.length;
                const label = hint(el.getAttribute('aria-label') || el.labels?.[0]?.innerText ||
                    el.placeholder || el.title || el.alt || (el.localName !== 'textarea' && el.innerText) || '');
                const role = el.getAttribute('role') || el.localName;
                elements.push({ref,path,role,label,disabled:!!el.disabled,checked:el.checked});
                refs.set(ref,new WeakRef(el));
            }
        }
        if (mode === 'wait') return {found:text.some(t=>t.includes(target)) || elements.some(e=>e.label.includes(target))};
        globalThis.hutrMcpRefs = refs;
        return {...size,title:hint(document.title),origin,text:text.join('\n').slice(0,8000),elements};
    }
    if (mode === 'focus' || mode === 'editable') {
        let el = document.activeElement;
        for (let i=0;i<20 && el;i++) {
            if (el.shadowRoot?.activeElement) el = el.shadowRoot.activeElement;
            else if (el.localName === 'iframe') {
                el = frameDoc(el)?.activeElement;
                if (!el) return {error:'frame'};
            } else break;
        }
        if (!el || protectedField(el)) return {error:'protected'};
        if (mode === 'editable' && (!visible(el) || el.readOnly || el.disabled ||
            !(el.isContentEditable || el.matches('textarea,input:not([type]),input[type=text],input[type=search],input[type=email],input[type=tel],input[type=url],input[type=number]'))))
            return {error:'focus'};
        return size;
    }
    if (mode === 'point') {
        const expected = target.ref && globalThis.hutrMcpRefs?.get(target.ref)?.deref();
        let {x,y} = target;
        if (target.ref) {
            if (!expected?.isConnected || !visible(expected) || expected.disabled) return {error:'stale'};
            const rect = expected.getBoundingClientRect();
            x = rect.left + rect.width/2;
            y = rect.top + rect.height/2;
            let doc = expected.ownerDocument;
            while (doc !== document) {
                const frame = doc.defaultView.frameElement;
                if (!frame) return {error:'frame'};
                const r = frame.getBoundingClientRect();
                x = r.x + (x + frame.clientLeft) * r.width / frame.offsetWidth;
                y = r.y + (y + frame.clientTop) * r.height / frame.offsetHeight;
                doc = frame.ownerDocument;
            }
        }
        if (!(x>=0 && y>=0 && x<innerWidth && y<innerHeight)) return {error:'outside'};
        let root=document,hit,px=x,py=y;
        for (let i=0;i<24;i++) {
            hit=root.elementFromPoint(px,py);
            if (!hit || protectedField(hit)) return {error:'protected'};
            if (hit.shadowRoot && hit.shadowRoot.elementFromPoint(px,py)!==hit) {
                root=hit.shadowRoot;
            } else if (hit.localName==='iframe') {
                root=frameDoc(hit);
                if (!root) return {error:'frame'};
                const r=hit.getBoundingClientRect();
                px=(px-r.x)*hit.offsetWidth/r.width-hit.clientLeft;
                py=(py-r.y)*hit.offsetHeight/r.height-hit.clientTop;
            } else break;
        }
        if (expected && hit!==expected && !expected.contains(hit)) return {error:'covered'};
        return {x,y};
    }
    return size;
}
