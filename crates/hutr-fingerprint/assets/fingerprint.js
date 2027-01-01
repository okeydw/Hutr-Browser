(function(config) {
    'use strict';
    if (!config || typeof config !== 'object') return;
    const isWorker = typeof globalThis.WorkerGlobalScope === 'function' && globalThis instanceof globalThis.WorkerGlobalScope;
    const isDiag = !isWorker && Boolean(
        globalThis.location &&
        globalThis.location.protocol === 'chrome-extension:' &&
        globalThis.location.pathname === '/diagnostics.html'
    );
    if (typeof globalThis.origin === 'string' && !/^(https?|null):?/.test(globalThis.origin) && !isDiag) return;

    const fnProto = Object.getPrototypeOf(function() {});
    const originalToString = fnProto.toString;
    const spoofedMethods = new WeakMap();
    let toStringPatched = false;

    const nativeToString = function toString() {
        if (spoofedMethods.has(this)) return spoofedMethods.get(this);
        return originalToString.call(this);
    };

    function mask(spoofed, name) {
        if (typeof spoofed === 'function') {
            if (!toStringPatched) {
                toStringPatched = true;
                spoofedMethods.set(nativeToString, 'function toString() { [native code] }');
                try {
                    Object.defineProperty(fnProto, 'toString', {
                        value: nativeToString,
                        writable: true,
                        configurable: true,
                    });
                } catch (_) {}
            }
            spoofedMethods.set(spoofed, 'function ' + (name || spoofed.name || '') + '() { [native code] }');
        }
        return spoofed;
    }

    function defineGetter(obj, prop, value) {
        if (!obj) return;
        const getter = mask(function() { return value; }, 'get ' + prop);
        try {
            Object.defineProperty(obj, prop, { get: getter, configurable: true, enumerable: true });
        } catch (_) {}
    }

    function mixHash(a, b, hi, lo) {
        let h = (lo ^ Math.imul(a | 0, 0x9e3779b1)) >>> 0;
        h = (h ^ Math.imul(b | 0, 0x85ebca6b)) >>> 0;
        h = (h ^ Math.imul(hi | 0, 0xc2b2ae35)) >>> 0;
        h ^= h >>> 16;
        h = Math.imul(h, 0x7feb352d) >>> 0;
        h ^= h >>> 15;
        h = Math.imul(h, 0x846ca68b) >>> 0;
        h ^= h >>> 16;
        return h >>> 0;
    }

    const seedHi = (config.seedHi >>> 0);
    const seedLo = (config.seedLo >>> 0);

    const navProto = globalThis.Navigator ? globalThis.Navigator.prototype : null;
    const workerNavProto = globalThis.WorkerNavigator ? globalThis.WorkerNavigator.prototype : null;
    const navTargets = [navProto, workerNavProto].filter(Boolean);
    if (navTargets.length === 0 && globalThis.navigator) {
        navTargets.push(globalThis.navigator);
    }

    function shouldOverride(prop, expected) {
        if (!globalThis.navigator) return true;
        try {
            return globalThis.navigator[prop] !== expected;
        } catch (_) {
            return true;
        }
    }

    for (const target of navTargets) {
        if (!globalThis.navigator || globalThis.navigator.webdriver !== false) {
            defineGetter(target, 'webdriver', false);
        }
        if (config.userAgent != null && shouldOverride('userAgent', config.userAgent)) {
            defineGetter(target, 'userAgent', config.userAgent);
        }
        if (config.appVersion != null && shouldOverride('appVersion', config.appVersion)) {
            defineGetter(target, 'appVersion', config.appVersion);
        }
        if (config.platform != null && shouldOverride('platform', config.platform)) {
            defineGetter(target, 'platform', config.platform);
        }
        if (config.vendor != null && target !== workerNavProto && shouldOverride('vendor', config.vendor)) {
            defineGetter(target, 'vendor', config.vendor);
        }
        if (config.productSub != null && target !== workerNavProto && shouldOverride('productSub', config.productSub)) {
            defineGetter(target, 'productSub', config.productSub);
        }
        if (config.hardwareConcurrency != null && shouldOverride('hardwareConcurrency', config.hardwareConcurrency)) {
            defineGetter(target, 'hardwareConcurrency', config.hardwareConcurrency);
        }
        if (config.maxTouchPoints != null && target !== workerNavProto && shouldOverride('maxTouchPoints', config.maxTouchPoints)) {
            defineGetter(target, 'maxTouchPoints', config.maxTouchPoints);
        }
        if (Array.isArray(config.languages) && config.languages.length > 0) {
            const frozenLangs = Object.freeze(config.languages.slice());
            defineGetter(target, 'language', frozenLangs[0]);
            defineGetter(target, 'languages', frozenLangs);
        }
        if (config.removeDeviceMemory) {
            try { delete target.deviceMemory; } catch (_) {}
            try { Object.defineProperty(target, 'deviceMemory', { get: mask(function() { return undefined; }, 'get deviceMemory'), configurable: true }); } catch (_) {}
        } else if (config.deviceMemory != null && shouldOverride('deviceMemory', config.deviceMemory)) {
            defineGetter(target, 'deviceMemory', config.deviceMemory);
        }
        if (config.oscpu != null) {
            defineGetter(target, 'oscpu', config.oscpu);
        }
        if (config.disableWebgpu) {
            try { delete target.gpu; } catch (_) {}
            try { Object.defineProperty(target, 'gpu', { get: mask(function() { return undefined; }, 'get gpu'), configurable: true }); } catch (_) {}
        }
    }

    if (!isDiag && config.hasWindowChrome === false && typeof globalThis.chrome !== 'undefined') {
        try { delete globalThis.chrome; } catch (_) {}
        try {
            Object.defineProperty(globalThis, 'chrome', { value: undefined, configurable: true, writable: true });
        } catch (_) {}
    }

    if (config.uaData === null && navTargets.length > 0) {
        for (const target of navTargets) {
            try {
                Object.defineProperty(target, 'userAgentData', {
                    get: mask(function() { return undefined; }, 'get userAgentData'),
                    configurable: true,
                });
            } catch (_) {}
        }
    } else if (config.uaData && typeof config.uaData === 'object') {
        const uad = config.uaData;
        const uaProto = globalThis.NavigatorUAData && globalThis.NavigatorUAData.prototype;
        const fakeUaData = uaProto ? Object.create(uaProto) : {};
        const brands = Object.freeze(uad.brands.map(b => Object.freeze({ brand: b.brand, version: b.version })));
        defineGetter(fakeUaData, 'brands', brands);
        defineGetter(fakeUaData, 'mobile', !!uad.mobile);
        defineGetter(fakeUaData, 'platform', uad.platform);
        try {
            Object.defineProperty(fakeUaData, 'getHighEntropyValues', {
                value: mask(function getHighEntropyValues(hints) {
                    const res = {
                        brands,
                        mobile: !!uad.mobile,
                        platform: uad.platform,
                    };
                    if (Array.isArray(hints)) {
                        for (const h of hints) {
                            if (h === 'architecture') res.architecture = uad.architecture;
                            else if (h === 'bitness') res.bitness = uad.bitness;
                            else if (h === 'fullVersionList') res.fullVersionList = uad.fullVersionList;
                            else if (h === 'model') res.model = '';
                            else if (h === 'platformVersion') res.platformVersion = uad.platformVersion;
                            else if (h === 'uaFullVersion') res.uaFullVersion = uad.uaFullVersion;
                            else if (h === 'wow64') res.wow64 = false;
                        }
                    }
                    return Promise.resolve(res);
                }, 'getHighEntropyValues'),
                configurable: true,
                writable: true,
                enumerable: false,
            });
            Object.defineProperty(fakeUaData, 'toJSON', {
                value: mask(function toJSON() {
                    return { brands, mobile: !!uad.mobile, platform: uad.platform };
                }, 'toJSON'),
                configurable: true,
                writable: true,
                enumerable: false,
            });
        } catch (_) {}
        for (const target of navTargets) {
            defineGetter(target, 'userAgentData', fakeUaData);
        }
    }

    if (config.screen && globalThis.Screen && globalThis.Screen.prototype) {
        const s = config.screen;
        defineGetter(globalThis.Screen.prototype, 'width', s.width);
        defineGetter(globalThis.Screen.prototype, 'height', s.height);
        defineGetter(globalThis.Screen.prototype, 'availWidth', s.availWidth);
        defineGetter(globalThis.Screen.prototype, 'availHeight', s.availHeight);
        defineGetter(globalThis.Screen.prototype, 'colorDepth', s.colorDepth);
        defineGetter(globalThis.Screen.prototype, 'pixelDepth', s.colorDepth);
        if (s.pixelRatio != null && globalThis.window) {
            defineGetter(globalThis.window, 'devicePixelRatio', s.pixelRatio);
        }
    }

    if (config.gpuVendor != null || config.gpuRenderer != null) {
        for (const ctxCtor of [globalThis.WebGLRenderingContext, globalThis.WebGL2RenderingContext]) {
            if (!ctxCtor || !ctxCtor.prototype) continue;
            const origGetParam = ctxCtor.prototype.getParameter;
            if (typeof origGetParam === 'function') {
                const spoofed = mask(function getParameter(param) {
                    if (param === 0x9245 && config.gpuVendor != null) return config.gpuVendor;
                    if (param === 0x9246 && config.gpuRenderer != null) return config.gpuRenderer;
                    return origGetParam.apply(this, arguments);
                }, 'getParameter');
                try {
                    Object.defineProperty(ctxCtor.prototype, 'getParameter', {
                        value: spoofed,
                        writable: true,
                        configurable: true,
                    });
                } catch (_) {}
            }
        }
    }

    if (config.canvasNoise && globalThis.CanvasRenderingContext2D && globalThis.HTMLCanvasElement) {
        const ctxProto = globalThis.CanvasRenderingContext2D.prototype;
        const canvasProto = globalThis.HTMLCanvasElement.prototype;
        const origGetImageData = ctxProto.getImageData;
        const origToDataURL = canvasProto.toDataURL;
        const origToBlob = canvasProto.toBlob;

        function perturb(imgData, sx, sy) {
            const d = imgData.data;
            const w = imgData.width || 1;
            const bx = sx | 0;
            const by = sy | 0;
            for (let i = 0; i < d.length; i += 4) {
                if (d[i + 3] === 0) continue;
                const px = i >>> 2;
                const x = (px % w) | 0;
                const y = (px / w) | 0;
                const hv = mixHash(bx + x, by + y, seedHi, seedLo || 1);
                if ((hv & 7) === 0) {
                    const ch = hv % 3;
                    const v = d[i + ch];
                    d[i + ch] = v < 128 ? v + 1 : v - 1;
                }
            }
            return imgData;
        }

        function clonePerturbed(sourceCanvas) {
            const tmp = globalThis.document.createElement('canvas');
            tmp.width = sourceCanvas.width;
            tmp.height = sourceCanvas.height;
            const ctx = tmp.getContext('2d');
            if (!ctx) return null;
            try {
                ctx.drawImage(sourceCanvas, 0, 0);
                const img = origGetImageData.call(ctx, 0, 0, tmp.width, tmp.height);
                perturb(img, 0, 0);
                ctx.putImageData(img, 0, 0);
                return tmp;
            } catch (_) {
                return null;
            }
        }

        if (typeof origGetImageData === 'function') {
            ctxProto.getImageData = mask(function getImageData(sx, sy, sw, sh) {
                const img = origGetImageData.apply(this, arguments);
                return perturb(img, sx, sy);
            }, 'getImageData');
        }

        if (typeof origToDataURL === 'function') {
            canvasProto.toDataURL = mask(function toDataURL(type, quality) {
                if (!this.width || !this.height || !globalThis.document) {
                    return origToDataURL.apply(this, arguments);
                }
                const clone = clonePerturbed(this);
                if (!clone) return origToDataURL.apply(this, arguments);
                return origToDataURL.apply(clone, arguments);
            }, 'toDataURL');
        }

        if (typeof origToBlob === 'function') {
            canvasProto.toBlob = mask(function toBlob(callback, type, quality) {
                if (!this.width || !this.height || !globalThis.document) {
                    return origToBlob.apply(this, arguments);
                }
                const clone = clonePerturbed(this);
                if (!clone) return origToBlob.apply(this, arguments);
                return origToBlob.apply(clone, arguments);
            }, 'toBlob');
        }

        if (globalThis.OffscreenCanvas && globalThis.OffscreenCanvas.prototype.convertToBlob) {
            const origConvertToBlob = globalThis.OffscreenCanvas.prototype.convertToBlob;
            globalThis.OffscreenCanvas.prototype.convertToBlob = mask(function convertToBlob(options) {
                try {
                    const tmp = new globalThis.OffscreenCanvas(this.width, this.height);
                    const ctx = tmp.getContext('2d');
                    if (ctx) {
                        ctx.drawImage(this, 0, 0);
                        const img = ctx.getImageData(0, 0, this.width, this.height);
                        perturb(img, 0, 0);
                        ctx.putImageData(img, 0, 0);
                        return origConvertToBlob.call(tmp, options);
                    }
                } catch (_) {}
                return origConvertToBlob.apply(this, arguments);
            }, 'convertToBlob');
        }
    }

    if (config.audioNoise && globalThis.AudioBuffer && globalThis.AudioBuffer.prototype) {
        const patchedChannels = new WeakMap();
        const origGetChannelData = globalThis.AudioBuffer.prototype.getChannelData;

        if (typeof origGetChannelData === 'function') {
            globalThis.AudioBuffer.prototype.getChannelData = mask(function getChannelData(channel) {
                const arr = origGetChannelData.apply(this, arguments);
                let channels = patchedChannels.get(this);
                if (!channels) {
                    channels = new Set();
                    patchedChannels.set(this, channels);
                }
                const ch = channel | 0;
                if (!channels.has(ch)) {
                    channels.add(ch);
                    for (let i = 0; i < arr.length; i++) {
                        const hv = mixHash(ch, i, seedHi, seedLo || 7);
                        arr[i] += ((hv % 100) - 50) * 1e-9;
                    }
                }
                return arr;
            }, 'getChannelData');
        }

        if (globalThis.AnalyserNode && globalThis.AnalyserNode.prototype.getFloatFrequencyData) {
            const origGetFloatFreq = globalThis.AnalyserNode.prototype.getFloatFrequencyData;
            globalThis.AnalyserNode.prototype.getFloatFrequencyData = mask(function getFloatFrequencyData(array) {
                origGetFloatFreq.apply(this, arguments);
                for (let i = 0; i < array.length; i++) {
                    const hv = mixHash(array.length, i, seedHi, seedLo || 13);
                    array[i] += ((hv % 100) - 50) * 1e-7;
                }
            }, 'getFloatFrequencyData');
        }
    }

    if (config.timezone && globalThis.Intl && globalThis.Intl.DateTimeFormat) {
        const OrigDTF = globalThis.Intl.DateTimeFormat;
        const origResolvedOptions = OrigDTF.prototype.resolvedOptions;
        if (typeof origResolvedOptions === 'function') {
            OrigDTF.prototype.resolvedOptions = mask(function resolvedOptions() {
                const opts = origResolvedOptions.apply(this, arguments);
                if (config.timezone) opts.timeZone = config.timezone;
                if (config.locale) opts.locale = config.locale;
                return opts;
            }, 'resolvedOptions');
        }
    }

    if (config.webrtcMode && config.webrtcMode !== 'real') {
        const blockRtc = mask(function RTCPeerConnection() {
            throw new globalThis.DOMException('WebRTC disabled', 'NotAllowedError');
        }, 'RTCPeerConnection');

        if (config.webrtcMode === 'disabled') {
            for (const key of ['RTCPeerConnection', 'webkitRTCPeerConnection', 'mozRTCPeerConnection']) {
                if (key in globalThis) {
                    try {
                        Object.defineProperty(globalThis, key, { value: blockRtc, configurable: true, writable: true });
                    } catch (_) {}
                }
            }
        } else if (config.webrtcMode === 'proxy_only') {
            const stripHost = (sdp) => {
                if (typeof sdp !== 'string') return sdp;
                return sdp.replace(/^a=candidate:.*\btyp\s+host\b.*\r?\n/gm, '');
            };
            const wrapPc = (pc) => {
                const descProp = Object.getOwnPropertyDescriptor(globalThis.RTCPeerConnection.prototype, 'localDescription');
                if (descProp && descProp.get) {
                    Object.defineProperty(pc, 'localDescription', {
                        get: mask(function() {
                            const desc = descProp.get.call(this);
                            if (desc && desc.sdp) {
                                return { type: desc.type, sdp: stripHost(desc.sdp) };
                            }
                            return desc;
                        }, 'get localDescription'),
                        configurable: true,
                    });
                }
                pc.addEventListener('icecandidate', (e) => {
                    if (e && e.candidate && typeof e.candidate.candidate === 'string' && /\btyp\s+host\b/.test(e.candidate.candidate)) {
                        try {
                            Object.defineProperty(e, 'candidate', { value: null, configurable: true });
                        } catch (_) {}
                    }
                });
                return pc;
            };
            for (const key of ['RTCPeerConnection', 'webkitRTCPeerConnection']) {
                const OrigPC = globalThis[key];
                if (typeof OrigPC !== 'function') continue;
                const Wrapped = mask(function() {
                    const pc = new OrigPC(...arguments);
                    return wrapPc(pc);
                }, key);
                Wrapped.prototype = OrigPC.prototype;
                try {
                    Object.defineProperty(globalThis, key, { value: Wrapped, configurable: true, writable: true });
                } catch (_) {}
            }
        }
    }
})
