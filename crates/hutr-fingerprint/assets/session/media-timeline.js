'use strict';

function hasAudioTrack(player) {
    if (!player.captureStream) return null;
    const stream = player.captureStream();
    try {
        return stream.getAudioTracks().length > 0;
    } finally {
        for (const track of stream.getTracks()) track.stop();
    }
}

class MediaTimeline {
    constructor(video, audio) {
        this.video = video;
        this.audio = audio;
        this.videoStart = 0;
        this.audioStart = 0;
        this.repeat = false;
        this.reset();
    }

    reset() {
        this.begin = 0;
        this.limit = Infinity;
    }

    get duration() {
        return Math.max(0, Math.min(this.video.duration - this.videoStart, this.audio.duration - this.audioStart));
    }

    get end() {
        return Math.min(this.limit, this.duration);
    }

    get current() {
        return Math.max(0, Math.min(this.video.currentTime - this.videoStart, this.duration));
    }

    seek(at) {
        const value = Math.max(0, Math.min(at, this.duration));
        this.video.currentTime = this.videoStart + value;
        this.audio.currentTime = this.audioStart + value;
    }

    get skew() {
        return this.audio.currentTime - (this.audioStart + this.current);
    }

    synchronize() {
        if (!this.video.seeking && !this.audio.seeking && Math.abs(this.skew) > 0.12) {
            this.audio.currentTime = this.audioStart + this.current;
        }
    }

    mark(first) {
        const at = this.current;
        if (first ? this.end - at < 0.25 : at - this.begin < 0.25) return false;
        if (first) this.begin = at;
        else this.limit = at;
        return true;
    }
}
