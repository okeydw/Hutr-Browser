(async () => {
    const devices = await navigator.mediaDevices.enumerateDevices();
    if (!devices.some(d=>d.label==='Hutr_Virtual_Camera') || !devices.some(d=>d.label==='Hutr_Virtual_Microphone')) {
        return devices.map(d=>d.label);
    }
    const id = name => devices.find(d => d.label === 'Hutr_Virtual_' + name).deviceId;
    const stream = await navigator.mediaDevices.getUserMedia({
        audio:{deviceId:{exact:id('Microphone')}, echoCancellation:false, noiseSuppression:false, autoGainControl:false},
        video:{deviceId:{exact:id('Camera')}}
    });
    const tracks = stream.getTracks();
    const context = new AudioContext();
    const analyser = context.createAnalyser();
    context.createMediaStreamSource(stream).connect(analyser);
    await context.resume();
    const draw = new OffscreenCanvas(48, 27).getContext('2d',{willReadFrequently:true});
    const reader = new MediaStreamTrackProcessor({track:stream.getVideoTracks()[0]}).readable.getReader();
    let frames = 0;
    (async () => {
        while (true) {
            const {done, value} = await reader.read();
            if (done) return;
            draw.drawImage(value, 0, 0, 48, 27);
            value.close();
            frames++;
        }
    })();
    window.measure = async () => {
        const before = frames;
        const samples = new Float32Array(analyser.fftSize);
        let peak = 0;
        for (let i=0;i<6;i++) {
            await new Promise(resolve => setTimeout(resolve,80));
            analyser.getFloatTimeDomainData(samples);
            for (const x of samples) peak = Math.max(peak,Math.abs(x));
        }
        const data = draw.getImageData(0,0,48,27).data;
        const rgb = [0,1,2].map(n=>Math.round(data.filter((_,i)=>i%4===n).reduce((a,b)=>a+b,0)/1296));
        return {live:tracks.every(t=>t.readyState==='live' && stream.getTrackById(t.id)===t),
            frames:frames-before,peak,rgb,light:Math.max(...rgb)};
    };
    return true;
})()
