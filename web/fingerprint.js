(function(config) {
    if (!/^https?:/.test(globalThis.origin)) return;

    const originalToString = Function.prototype.toString;
    const spoofedMethods = new WeakMap();
    Function.prototype.toString = function() {
        if (spoofedMethods.has(this)) return originalToString.call(spoofedMethods.get(this));
        return originalToString.call(this);
    };

    function mask(orig, spoofed) {
        spoofedMethods.set(spoofed, orig);
    }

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
            const spoofed = function (param) {
                if (param === 0x9245) return config.gpuVendor ?? getParameter.apply(this, arguments);
                if (param === 0x9246) return config.gpuRenderer ?? getParameter.apply(this, arguments);
                return getParameter.apply(this, arguments);
            };
            mask(getParameter, spoofed);
            context.prototype.getParameter = spoofed;
        }
    }

    if (config.canvasNoise) {
        const ctxProto = CanvasRenderingContext2D.prototype;
        const origGetImageData = ctxProto.getImageData;
        const origToDataURL = HTMLCanvasElement.prototype.toDataURL;

        function perturb(imgData, sx, sy) {
            const d = imgData.data, w = imgData.width, h = imgData.height;
            for (let i = 0; i < d.length; i += 4) {
                if (d[i + 3] === 0) continue;
                const x = Math.floor((i / 4) % w);
                const y = Math.floor((i / 4) / w);
                const hv = mixHash(sx + x, sy + y, config.noiseSeed || 1);
                if ((hv & 3) === 0) {
                    const ch = hv % 3;
                    d[i + ch] = d[i + ch] < 128 ? d[i + ch] + 1 : d[i + ch] - 1;
                }
            }
            return imgData;
        }

        ctxProto.getImageData = function(sx, sy, sw, sh) {
            return perturb(origGetImageData.apply(this, arguments), sx, sy);
        };
        mask(origGetImageData, ctxProto.getImageData);

        HTMLCanvasElement.prototype.toDataURL = function(type, quality) {
            if (this.width === 0 || this.height === 0) return origToDataURL.call(this, type, quality);
            const canvas = document.createElement('canvas');
            canvas.width = this.width; canvas.height = this.height;
            const ctx = canvas.getContext('2d');
            try {
                ctx.drawImage(this, 0, 0);
            } catch (e) {
                return origToDataURL.call(this, type, quality);
            }
            const img = ctx.getImageData(0, 0, this.width, this.height);
            perturb(img, 0, 0);
            ctx.putImageData(img, 0, 0);
            return canvas.toDataURL(type, quality);
        };
        mask(origToDataURL, HTMLCanvasElement.prototype.toDataURL);
    }

    if (config.audioNoise) {
        const audioCache = new WeakMap();
        const origGetChannelData = AudioBuffer.prototype.getChannelData;
        const origGetFloatFrequencyData = AnalyserNode.prototype.getFloatFrequencyData;

        AudioBuffer.prototype.getChannelData = function(channel) {
            const arr = origGetChannelData.apply(this, arguments);
            if (!audioCache.has(this)) {
                const noise = new Float32Array(arr.length);
                for(let i = 0; i < noise.length; i++) {
                    const hv = mixHash(channel, i, config.noiseSeed || 7);
                    noise[i] = ((hv % 100) - 50) * 1e-9;
                }
                audioCache.set(this, noise);
            }
            const noise = audioCache.get(this);
            for (let i = 0; i < arr.length; i++) {
                arr[i] += noise[i];
            }
            return arr;
        };
        mask(origGetChannelData, AudioBuffer.prototype.getChannelData);

        AnalyserNode.prototype.getFloatFrequencyData = function(array) {
            origGetFloatFrequencyData.apply(this, arguments);
            for (let i = 0; i < array.length; i++) {
                const hv = mixHash(array.length, i, config.noiseSeed || 13);
                array[i] += ((hv % 100) - 50) * 1e-9;
            }
        };
        mask(origGetFloatFrequencyData, AnalyserNode.prototype.getFloatFrequencyData);
    }

    if (config.webrtcMode) {
        const blockRtc = function() { throw new DOMException('WebRTC disabled', 'NotAllowedError'); };
        
        if (config.webrtcMode === 'disabled') {
            Object.defineProperty(globalThis, 'RTCPeerConnection', { value: blockRtc, configurable: true });
            Object.defineProperty(globalThis, 'webkitRTCPeerConnection', { value: blockRtc, configurable: true });
        } else if (config.webrtcMode === 'proxy_only') {
            const wrap = (pc) => {
                const descProp = Object.getOwnPropertyDescriptor(RTCPeerConnection.prototype, 'localDescription');
                Object.defineProperty(pc, 'localDescription', {
                    get() {
                        const desc = descProp.get.call(this);
                        if (desc && desc.sdp) desc.sdp = desc.sdp.replace(/a=candidate:.*typ host.*\r\n/g, '');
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
            if (OrigPC) {
                globalThis.RTCPeerConnection = function(...args) {
                    const pc = new OrigPC(...args);
                    wrap(pc);
                    return pc;
                };
                globalThis.RTCPeerConnection.prototype = OrigPC.prototype;
            }
            
            const OrigWebKitPC = globalThis.webkitRTCPeerConnection;
            if (OrigWebKitPC) {
                globalThis.webkitRTCPeerConnection = function(...args) {
                    const pc = new OrigWebKitPC(...args);
                    wrap(pc);
                    return pc;
                };
                globalThis.webkitRTCPeerConnection.prototype = OrigWebKitPC.prototype;
            }
        }
    }
})(config_json);