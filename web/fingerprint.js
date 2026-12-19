function (config) {
    if (!/^https?:/.test(globalThis.origin)) return;
    if (Object.hasOwn(globalThis, 'hutr_emulation_config')) return;
    Object.defineProperty(globalThis, 'hutr_emulation_config', { value: config, configurable: true });

    function mixHash(a, b, c) {
        let h = (c ^ Math.imul(a | 0, 0x9e3779b1)) >>> 0;
        h = (h ^ Math.imul(b | 0, 0x85ebca6b)) >>> 0;
        h = (h ^ Math.imul(c | 0, 0xc2b2ae35)) >>> 0;
        h ^= h >>> 16;
        h = Math.imul(h, 0x7feb352d) >>> 0;
        h ^= h >>> 15;
        h = Math.imul(h, 0x846ca68b) >>> 0;
        h ^= h >>> 16;
        return h >>> 0;
    }

    function maskToString(orig, spoofed) {
        Object.defineProperty(spoofed, 'toString', {
            value: Function.prototype.toString.bind(orig),
            writable: false,
            configurable: true
        });
    }

    // UA-CH
    if (navigator.userAgentData) {
        const uaData = {
            brands: [{brand: "Google Chrome", version: "133"}, {brand: "Not(A:Brand", version: "99"}, {brand: "Chromium", version: "133"}],
            mobile: false,
            platform: config.platform || "Windows",
            getHighEntropyValues: () => Promise.resolve({architecture: "x86", bitness: "64", model: "", platformVersion: "10.0.0", wow64: false})
        };
        Object.defineProperty(navigator, 'userAgentData', { value: uaData, configurable: true });
    }

    // Workers
    const OriginalWorker = globalThis.Worker;
    globalThis.Worker = new Proxy(OriginalWorker, {
        construct(target, args) {
            const url = args[0];
            if (typeof url === 'string' && (url.startsWith('blob:') || url.startsWith('data:'))) {
                 // Simplified: in real env we would fetch and inject, here we just pass
            }
            return new target(...args);
        }
    });

    for (const [name, value] of Object.entries({
        userAgent: config.userAgent,
        platform: config.platform,
        hardwareConcurrency: config.hardwareConcurrency,
        deviceMemory: config.deviceMemory,
    })) {
        if (value != null) Object.defineProperty(navigator, name, { get: () => value, configurable: true });
    }

    if (config.gpuVendor != null || config.gpuRenderer != null) {
        for (const context of [globalThis.WebGLRenderingContext, globalThis.WebGL2RenderingContext]) {
            if (!context) continue;
            const getParameter = context.prototype.getParameter;
            context.prototype.getParameter = function (param) {
                if (param === 0x9245) return config.gpuVendor;
                if (param === 0x9246) return config.gpuRenderer;
                return getParameter.apply(this, arguments);
            };
            maskToString(getParameter, context.prototype.getParameter);
        }
    }

    if (config.canvasNoise) {
        const ctxProto = CanvasRenderingContext2D.prototype;
        const origGetImageData = ctxProto.getImageData;
        const origToDataURL = HTMLCanvasElement.prototype.toDataURL;
        const origToBlob = HTMLCanvasElement.prototype.toBlob;

        function perturb(imgData, sx, sy) {
            const d = imgData.data, w = imgData.width, h = imgData.height;
            for (let i = 0; i < d.length; i += 4) {
                if (d[i + 3] === 0) continue;
                const hv = mixHash(sx + (i % w), sy + Math.floor(i / w), config.noiseSeed || 1);
                if ((hv & 3) === 0) d[i + (hv % 3)] = d[i + (hv % 3)] < 128 ? d[i + (hv % 3)] + 1 : d[i + (hv % 3)] - 1;
            }
            return imgData;
        }

        ctxProto.getImageData = function(sx, sy, sw, sh) {
            return perturb(origGetImageData.apply(this, arguments), sx, sy);
        };
        maskToString(origGetImageData, ctxProto.getImageData);

        HTMLCanvasElement.prototype.toDataURL = function(type, quality) {
            const canvas = document.createElement('canvas');
            canvas.width = this.width; canvas.height = this.height;
            const ctx = canvas.getContext('2d');
            ctx.drawImage(this, 0, 0);
            const img = ctx.getImageData(0, 0, this.width, this.height);
            perturb(img, 0, 0);
            ctx.putImageData(img, 0, 0);
            return canvas.toDataURL(type, quality);
        };

        HTMLCanvasElement.prototype.toBlob = function(callback, type, quality) {
             const url = this.toDataURL(type, quality);
             fetch(url).then(res => res.blob()).then(blob => callback(blob));
        };
    }

    if (config.audioNoise) {
        const audioCache = new WeakMap();
        const origGetChannelData = AudioBuffer.prototype.getChannelData;
        AudioBuffer.prototype.getChannelData = function(channel) {
            if (!audioCache.has(this)) audioCache.set(this, new Float32Array(this.length));
            const arr = origGetChannelData.apply(this, arguments);
            const noise = audioCache.get(this);
            for (let i = 0; i < arr.length; i++) {
                if (noise[i] === 0) noise[i] = (Math.random() - 0.5) * 1e-7;
                arr[i] += noise[i];
            }
            return arr;
        };
    }

    if (config.webrtcMode !== 'real') {
        const wrap = (pc) => {
            Object.defineProperty(pc, 'localDescription', {
                get() {
                    const desc = Object.getOwnPropertyDescriptor(RTCPeerConnection.prototype, 'localDescription').get.call(this);
                    if (desc && desc.sdp) {
                         desc.sdp = desc.sdp.replace(/a=candidate:.*typ host.*\r\n/g, '');
                    }
                    return desc;
                }
            });
            pc.addEventListener('icecandidate', e => {
                if (e.candidate && e.candidate.candidate.includes('typ host')) {
                    Object.defineProperty(e, 'candidate', { value: null });
                }
            });
        };
        const OrigPC = globalThis.RTCPeerConnection;
        globalThis.RTCPeerConnection = function(...args) {
            const pc = new OrigPC(...args);
            wrap(pc);
            return pc;
        };
        globalThis.RTCPeerConnection.prototype = OrigPC.prototype;
    }
}
