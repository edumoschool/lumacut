//! Timeline editing operations. All functions keep tracks sorted and
//! non-overlapping. When a clip cannot be placed on the requested track,
//! a new track is created above it (CapCut behaviour).

use crate::model::*;

pub const MIN_CLIP: f64 = 1.0 / 30.0;
const EPS: f64 = 1e-6;

/// Longest timeline duration a clip may have given its source (None = unbounded).
pub fn max_duration(project: &Project, clip: &Clip) -> Option<f64> {
    if clip.freeze {
        return None;
    }
    match &clip.content {
        ClipContent::Media { media_id, in_point } => {
            let m = project.media(*media_id)?;
            if m.is_unbounded() {
                None
            } else {
                Some(((m.duration - in_point) / clip.speed).max(MIN_CLIP))
            }
        }
        _ => None,
    }
}

pub fn is_free(track: &Track, start: f64, end: f64, ignore: Option<Id>) -> bool {
    track
        .clips
        .iter()
        .filter(|c| Some(c.id) != ignore)
        .all(|c| end <= c.start + EPS || start >= c.end() - EPS)
}

/// Insert a new empty track of `kind` at `index` and return its index.
pub fn insert_track(project: &mut Project, kind: TrackKind, index: usize) -> usize {
    let id = project.alloc_id();
    let n = project.tracks.iter().filter(|t| t.kind == kind).count() + 1;
    let name = match kind {
        TrackKind::Video => format!("Video {n}"),
        TrackKind::Audio => format!("Audio {n}"),
    };
    let idx = index.min(project.tracks.len());
    project.tracks.insert(
        idx,
        Track { id, kind, name, muted: false, hidden: false, locked: false, clips: Vec::new() },
    );
    idx
}

pub fn first_track_of(project: &Project, kind: TrackKind) -> Option<usize> {
    project.tracks.iter().position(|t| t.kind == kind)
}

pub fn track_kind_for_clip(project: &Project, clip: &Clip) -> TrackKind {
    match &clip.content {
        ClipContent::Media { media_id, .. } => match project.media(*media_id).map(|m| m.kind) {
            Some(MediaKind::Audio) => TrackKind::Audio,
            _ => TrackKind::Video,
        },
        _ => TrackKind::Video,
    }
}

/// Place a clip on `track_idx` if free, otherwise on a new track inserted
/// directly above it. Returns the track index used.
pub fn place_clip(project: &mut Project, clip: Clip, track_idx: Option<usize>) -> usize {
    let kind = track_kind_for_clip(project, &clip);
    place_clip_on(project, clip, kind, track_idx)
}

/// Like [`place_clip`] but with an explicit track kind (e.g. video media on an audio track).
pub fn place_clip_on(project: &mut Project, mut clip: Clip, kind: TrackKind, track_idx: Option<usize>) -> usize {
    clip.start = clip.start.max(0.0);
    let ti = match track_idx {
        Some(i) if i < project.tracks.len() && project.tracks[i].kind == kind => i,
        _ => match first_track_of(project, kind) {
            Some(i) => i,
            None => insert_track(project, kind, project.tracks.len()),
        },
    };
    let ti = if is_free(&project.tracks[ti], clip.start, clip.end(), None) && !project.tracks[ti].locked {
        ti
    } else {
        // Look for an existing free track of the same kind above, else create one.
        let mut found = None;
        for i in ti + 1..project.tracks.len() {
            let t = &project.tracks[i];
            if t.kind == kind && !t.locked && is_free(t, clip.start, clip.end(), None) {
                found = Some(i);
                break;
            }
        }
        match found {
            Some(i) => i,
            None => insert_track(project, kind, ti + 1),
        }
    };
    project.tracks[ti].clips.push(clip);
    project.tracks[ti].sort();
    ti
}

/// Create a clip for a media asset. Audio from video files stays on the video clip.
pub fn new_media_clip(project: &mut Project, media_id: Id, start: f64) -> Option<Clip> {
    let m = project.media(media_id)?.clone();
    let id = project.alloc_id();
    let dur = match m.kind {
        MediaKind::Image => 5.0,
        _ => m.duration.max(MIN_CLIP),
    };
    let mut c = Clip::new(id, m.name.clone(), project.settings.snap(start), dur, ClipContent::Media { media_id, in_point: 0.0 });
    if m.kind == MediaKind::Audio {
        c.transform.opacity.value = 1.0;
    }
    Some(c)
}

pub fn add_media(project: &mut Project, media_id: Id, start: f64, track_idx: Option<usize>) -> Option<Id> {
    let clip = new_media_clip(project, media_id, start)?;
    let id = clip.id;
    place_clip(project, clip, track_idx);
    Some(id)
}

/// Append media to the end of the main (first) track of its kind.
pub fn append_media(project: &mut Project, media_id: Id) -> Option<Id> {
    let kind = match project.media(media_id)?.kind {
        MediaKind::Audio => TrackKind::Audio,
        _ => TrackKind::Video,
    };
    let ti = first_track_of(project, kind);
    let start = ti.map(|i| project.tracks[i].end()).unwrap_or(0.0);
    add_media(project, media_id, start, ti)
}

pub fn add_text(project: &mut Project, text: TextContent, start: f64, duration: f64) -> Id {
    let id = project.alloc_id();
    let name = text.text.lines().next().unwrap_or("Text").chars().take(24).collect::<String>();
    let clip = Clip::new(id, name, project.settings.snap(start), duration, ClipContent::Text(text));
    // Text goes on the top-most video track (creating an overlay track if needed).
    let top = project.tracks.iter().rposition(|t| t.kind == TrackKind::Video);
    let ti = match top {
        Some(i) if i > 0 || project.tracks.iter().filter(|t| t.kind == TrackKind::Video).count() > 1 => Some(i),
        Some(i) => Some(insert_track(project, TrackKind::Video, i + 1)),
        None => None,
    };
    place_clip(project, clip, ti);
    id
}

/// Add an effect layer (applies `effects` to everything below it) on the
/// top-most video track.
pub fn add_effect_layer(project: &mut Project, effects: Vec<crate::effects::Effect>, start: f64, duration: f64) -> Id {
    let id = project.alloc_id();
    let name = effects.first().map(|e| e.kind.label()).unwrap_or("Effect").to_string();
    let mut clip = Clip::new(id, name, project.settings.snap(start), duration, ClipContent::Adjustment);
    clip.effects = effects;
    let top = project.tracks.iter().rposition(|t| t.kind == TrackKind::Video);
    let ti = match top {
        Some(i) if project.tracks.iter().filter(|t| t.kind == TrackKind::Video).count() > 1 => Some(i),
        Some(i) => Some(insert_track(project, TrackKind::Video, i + 1)),
        None => None,
    };
    place_clip_on(project, clip, TrackKind::Video, ti);
    id
}

/// Add an element. Backgrounds go on the bottom video track, everything
/// else on the top-most one (like text).
pub fn add_element(project: &mut Project, content: crate::elements::ElementContent, start: f64, duration: f64) -> Id {
    let id = project.alloc_id();
    let bg = content.kind.is_background();
    let clip = Clip::new(id, content.kind.label(), project.settings.snap(start), duration, ClipContent::Element(content));
    let videos = project.tracks.iter().filter(|t| t.kind == TrackKind::Video).count();
    let ti = if bg {
        // Under everything: reuse the bottom track if free there, else slide a new one beneath it.
        match first_track_of(project, TrackKind::Video) {
            Some(i) if is_free(&project.tracks[i], clip.start, clip.end(), None) && !project.tracks[i].locked => Some(i),
            Some(i) => Some(insert_track(project, TrackKind::Video, i)),
            None => None,
        }
    } else {
        match project.tracks.iter().rposition(|t| t.kind == TrackKind::Video) {
            Some(i) if videos > 1 => Some(i),
            Some(i) => Some(insert_track(project, TrackKind::Video, i + 1)),
            None => None,
        }
    };
    place_clip_on(project, clip, TrackKind::Video, ti);
    id
}

/// Add an audio asset (e.g. a built-in sound effect) at `start`, reusing the
/// project's media entry when the same file was added before.
pub fn add_sound(project: &mut Project, mut asset: MediaAsset, start: f64) -> Option<Id> {
    let mid = match project.media.iter().find(|m| m.path == asset.path) {
        Some(m) => m.id,
        None => {
            asset.id = project.alloc_id();
            let id = asset.id;
            project.media.push(asset);
            id
        }
    };
    add_media(project, mid, start, None)
}

pub fn add_solid(project: &mut Project, color: [u8; 4], start: f64, duration: f64) -> Id {
    let id = project.alloc_id();
    let clip = Clip::new(id, "Color", project.settings.snap(start), duration, ClipContent::Solid { color });
    place_clip(project, clip, first_track_of(project, TrackKind::Video));
    id
}

/// Move a clip to a new start time and (optionally) another track.
/// If the destination is occupied a new track is created.
pub fn move_clip(project: &mut Project, clip_id: Id, new_start: f64, target_track: Option<Id>) -> bool {
    let Some((ti, ci)) = project.find_clip(clip_id) else { return false };
    if project.tracks[ti].locked {
        return false;
    }
    let mut clip = project.tracks[ti].clips.remove(ci);
    let kind = project.tracks[ti].kind;
    clip.start = project.settings.snap(new_start.max(0.0));
    let dest = target_track
        .and_then(|id| project.track_index(id))
        .filter(|&i| project.tracks[i].kind == kind)
        .unwrap_or(ti);
    place_clip_on(project, clip, kind, Some(dest));
    cleanup_tracks(project);
    true
}

/// Trim the head of a clip so it starts at `new_start` (content stays anchored).
pub fn trim_start(project: &mut Project, clip_id: Id, new_start: f64) {
    let Some((ti, ci)) = project.find_clip(clip_id) else { return };
    let fps = project.settings.fps;
    let prev_end = if ci > 0 { project.tracks[ti].clips[ci - 1].end() } else { 0.0 };
    let clip = project.tracks[ti].clips[ci].clone();
    let end = clip.end();
    let mut s = ((new_start * fps).round() / fps).clamp(prev_end, end - MIN_CLIP);
    // Can't extend before the source's start.
    if let ClipContent::Media { media_id, in_point } = &clip.content {
        let unbounded = project.media(*media_id).map(|m| m.is_unbounded()).unwrap_or(false);
        if !unbounded && !clip.freeze {
            let earliest = clip.start - in_point / clip.speed;
            s = s.max(earliest);
        }
    }
    let delta = s - clip.start;
    let c = &mut project.tracks[ti].clips[ci];
    c.start = s;
    c.duration = end - s;
    if let ClipContent::Media { in_point, .. } = &mut c.content {
        if !c.freeze {
            *in_point = (*in_point + delta * c.speed).max(0.0);
        }
    }
    c.shift_keys(-delta);
}

/// Trim the tail of a clip so it ends at `new_end`.
pub fn trim_end(project: &mut Project, clip_id: Id, new_end: f64) {
    let Some((ti, ci)) = project.find_clip(clip_id) else { return };
    let fps = project.settings.fps;
    let next_start = project.tracks[ti].clips.get(ci + 1).map(|c| c.start).unwrap_or(f64::MAX);
    let clip = project.tracks[ti].clips[ci].clone();
    let mut e = ((new_end * fps).round() / fps).clamp(clip.start + MIN_CLIP, next_start);
    if let Some(maxd) = max_duration(project, &clip) {
        e = e.min(clip.start + maxd);
    }
    project.tracks[ti].clips[ci].duration = e - clip.start;
}

/// Split a clip at timeline time `t`. Returns the id of the new right-hand clip.
pub fn split_clip(project: &mut Project, clip_id: Id, t: f64) -> Option<Id> {
    let (ti, ci) = project.find_clip(clip_id)?;
    if project.tracks[ti].locked {
        return None;
    }
    let t = project.settings.snap(t);
    let clip = project.tracks[ti].clips[ci].clone();
    if t <= clip.start + MIN_CLIP / 2.0 || t >= clip.end() - MIN_CLIP / 2.0 {
        return None;
    }
    let new_id = project.alloc_id();
    let local = t - clip.start;
    let mut left = clip.clone();
    let mut right = clip.clone();
    right.id = new_id;
    left.duration = local;
    right.start = t;
    right.duration = clip.duration - local;
    if let ClipContent::Media { in_point, .. } = &mut right.content {
        if !clip.freeze {
            *in_point += local * clip.speed;
        }
    }
    left.crop_keys(0.0, local);
    right.crop_keys(local, f64::INFINITY);
    left.anim_out = None;
    left.audio_fade_out = 0.0;
    right.anim_in = None;
    right.transition_in = None;
    right.audio_fade_in = 0.0;
    let track = &mut project.tracks[ti];
    track.clips[ci] = left;
    track.clips.insert(ci + 1, right);
    Some(new_id)
}

/// Split the selected clip at `t`, or if none is selected, every clip under `t`.
pub fn split_at(project: &mut Project, t: f64, selected: Option<Id>) -> Vec<Id> {
    if let Some(id) = selected {
        if project.clip(id).map(|c| c.contains(t)).unwrap_or(false) {
            return split_clip(project, id, t).into_iter().collect();
        }
    }
    let ids: Vec<Id> = project
        .tracks
        .iter()
        .filter(|tr| !tr.locked)
        .flat_map(|tr| tr.clips.iter().filter(|c| c.contains(t)).map(|c| c.id))
        .collect();
    ids.into_iter().filter_map(|id| split_clip(project, id, t)).collect()
}

pub fn delete_clip(project: &mut Project, clip_id: Id) -> bool {
    let Some((ti, ci)) = project.find_clip(clip_id) else { return false };
    if project.tracks[ti].locked {
        return false;
    }
    project.tracks[ti].clips.remove(ci);
    cleanup_tracks(project);
    true
}

/// Delete a clip and close the gap on its track.
pub fn ripple_delete(project: &mut Project, clip_id: Id) -> bool {
    let Some((ti, ci)) = project.find_clip(clip_id) else { return false };
    if project.tracks[ti].locked {
        return false;
    }
    let removed = project.tracks[ti].clips.remove(ci);
    let gap = removed.duration;
    for c in project.tracks[ti].clips.iter_mut().filter(|c| c.start >= removed.start) {
        c.start = (c.start - gap).max(0.0);
    }
    cleanup_tracks(project);
    true
}

/// Close every gap on a track (magnetic main track behaviour).
pub fn close_gaps(project: &mut Project, track_idx: usize) {
    let mut t = 0.0;
    for c in &mut project.tracks[track_idx].clips {
        c.start = t;
        t = c.end();
    }
}

/// Delete the part of the clip left of the playhead (CapCut "Q").
pub fn trim_left_to(project: &mut Project, clip_id: Id, t: f64) {
    if project.clip(clip_id).map(|c| c.contains(t)).unwrap_or(false) {
        trim_start(project, clip_id, t);
    }
}

/// Delete the part of the clip right of the playhead (CapCut "W").
pub fn trim_right_to(project: &mut Project, clip_id: Id, t: f64) {
    if project.clip(clip_id).map(|c| c.contains(t)).unwrap_or(false) {
        trim_end(project, clip_id, t);
    }
}

pub fn duplicate_clip(project: &mut Project, clip_id: Id) -> Option<Id> {
    let (ti, ci) = project.find_clip(clip_id)?;
    let mut c = project.tracks[ti].clips[ci].clone();
    let kind = project.tracks[ti].kind;
    c.id = project.alloc_id();
    c.start = c.end();
    let id = c.id;
    place_clip_on(project, c, kind, Some(ti));
    Some(id)
}

/// Paste clips (keeping their relative offsets) with the first at time `t`.
pub fn paste_clips(project: &mut Project, clips: &[(TrackKind, Clip)], t: f64) -> Vec<Id> {
    let base = clips.iter().map(|(_, c)| c.start).fold(f64::MAX, f64::min);
    let mut ids = Vec::new();
    for (kind, c) in clips {
        let mut c = c.clone();
        c.id = project.alloc_id();
        c.start = t + (c.start - base);
        ids.push(c.id);
        let ti = first_track_of(project, *kind);
        place_clip_on(project, c, *kind, ti);
    }
    ids
}

/// Insert a freeze-frame of `dur` seconds at `t` inside a video clip and
/// push the rest of the track to the right.
pub fn freeze_frame(project: &mut Project, clip_id: Id, t: f64, dur: f64) -> Option<Id> {
    let (ti, _) = project.find_clip(clip_id)?;
    let clip = project.clip(clip_id)?.clone();
    let media = project.media(clip.media_id()?)?;
    if media.kind != MediaKind::Video {
        return None;
    }
    let t = project.settings.snap(t.clamp(clip.start, clip.end()));
    let src = clip.source_time(t);
    // Shift everything at/after t on this track.
    for c in project.tracks[ti].clips.iter_mut().filter(|c| c.start >= t - EPS && c.id != clip_id) {
        c.start += dur;
    }
    let right = split_clip(project, clip_id, t);
    if let Some(r) = right {
        if let Some(c) = project.clip_mut(r) {
            c.start += dur;
        }
    }
    let id = project.alloc_id();
    let mut f = clip.clone();
    f.id = id;
    f.name = format!("{} (freeze)", clip.name);
    f.start = t;
    f.duration = dur;
    f.freeze = true;
    f.transition_in = None;
    f.anim_in = None;
    f.anim_out = None;
    f.bake_keys(t - clip.start);
    f.volume = 0.0;
    if let ClipContent::Media { in_point, .. } = &mut f.content {
        *in_point = src;
    }
    project.tracks[ti].clips.push(f);
    project.tracks[ti].sort();
    Some(id)
}

/// Copy a video clip's audio to an audio track and mute the original.
pub fn detach_audio(project: &mut Project, clip_id: Id) -> Option<Id> {
    let clip = project.clip(clip_id)?.clone();
    let m = project.media(clip.media_id()?)?;
    if !m.has_audio || m.kind != MediaKind::Video {
        return None;
    }
    let id = project.alloc_id();
    let mut a = clip.clone();
    a.id = id;
    a.name = format!("{} (audio)", clip.name);
    a.transition_in = None;
    a.anim_in = None;
    a.anim_out = None;
    project.clip_mut(clip_id)?.volume = 0.0;
    let ti = first_track_of(project, TrackKind::Audio);
    place_clip_on(project, a, TrackKind::Audio, ti);
    Some(id)
}

/// Clamp a transition so it fits inside both neighbours.
pub fn clamp_transition(project: &Project, clip_id: Id, dur: f64) -> f64 {
    let Some((ti, ci)) = project.find_clip(clip_id) else { return dur };
    let track = &project.tracks[ti];
    let b = &track.clips[ci];
    let mut d = dur.min(b.duration);
    if ci > 0 {
        let a = &track.clips[ci - 1];
        if (a.end() - b.start).abs() < 0.05 {
            d = d.min(a.duration);
        }
    }
    d.max(MIN_CLIP)
}

/// Remove empty tracks, keeping at least one video and one audio track.
pub fn cleanup_tracks(project: &mut Project) {
    for kind in [TrackKind::Video, TrackKind::Audio] {
        let first = first_track_of(project, kind);
        let mut i = 0;
        while i < project.tracks.len() {
            let t = &project.tracks[i];
            if t.kind == kind && t.clips.is_empty() && Some(i) != first {
                project.tracks.remove(i);
            } else {
                i += 1;
            }
        }
    }
}

/// Snap `t` to nearby edit points (clip edges, playhead, zero) if within
/// `threshold` seconds. Returns the snapped time and whether it snapped.
pub fn snap_time(project: &Project, t: f64, threshold: f64, exclude: Option<Id>, playhead: f64) -> (f64, bool) {
    let mut best = t;
    let mut best_d = threshold;
    let mut check = |p: f64| {
        let d = (p - t).abs();
        if d < best_d {
            best_d = d;
            best = p;
        }
    };
    check(0.0);
    check(playhead);
    for tr in &project.tracks {
        for c in &tr.clips {
            if Some(c.id) == exclude {
                continue;
            }
            check(c.start);
            check(c.end());
        }
    }
    (best, best_d < threshold)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project_with_video(dur: f64) -> (Project, Id) {
        let mut p = Project::new("t", ProjectSettings::default());
        let id = p.alloc_id();
        p.media.push(MediaAsset {
            id,
            path: "a.mp4".into(),
            name: "a".into(),
            kind: MediaKind::Video,
            duration: dur,
            width: 1920,
            height: 1080,
            fps: 30.0,
            has_audio: true,
            has_video: true,
            proxy_path: None,
        });
        (p, id)
    }

    #[test]
    fn split_preserves_source_mapping() {
        let (mut p, m) = project_with_video(10.0);
        let c = append_media(&mut p, m).unwrap();
        let r = split_clip(&mut p, c, 4.0).unwrap();
        let left = p.clip(c).unwrap();
        let right = p.clip(r).unwrap();
        assert!((left.duration - 4.0).abs() < 1e-9);
        assert!((right.start - 4.0).abs() < 1e-9);
        assert!((right.in_point() - 4.0).abs() < 1e-9);
        assert!((right.source_time(5.0) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn overlapping_placement_creates_track() {
        let (mut p, m) = project_with_video(10.0);
        append_media(&mut p, m).unwrap();
        let before = p.tracks.len();
        add_media(&mut p, m, 2.0, Some(0)).unwrap();
        assert_eq!(p.tracks.len(), before + 1);
    }

    #[test]
    fn trim_respects_media_length() {
        let (mut p, m) = project_with_video(10.0);
        let c = append_media(&mut p, m).unwrap();
        trim_end(&mut p, c, 50.0);
        assert!((p.clip(c).unwrap().duration - 10.0).abs() < 1e-6);
        trim_start(&mut p, c, 3.0);
        let cl = p.clip(c).unwrap();
        assert!((cl.in_point() - 3.0).abs() < 1e-6 && (cl.duration - 7.0).abs() < 1e-6);
        trim_start(&mut p, c, -5.0);
        assert!(p.clip(c).unwrap().in_point().abs() < 1e-6);
    }

    #[test]
    fn ripple_delete_closes_gap() {
        let (mut p, m) = project_with_video(5.0);
        let a = append_media(&mut p, m).unwrap();
        let b = append_media(&mut p, m).unwrap();
        ripple_delete(&mut p, a);
        assert!(p.clip(b).unwrap().start.abs() < 1e-9);
    }

    #[test]
    fn freeze_frame_inserts_and_shifts() {
        let (mut p, m) = project_with_video(10.0);
        let c = append_media(&mut p, m).unwrap();
        let f = freeze_frame(&mut p, c, 4.0, 2.0).unwrap();
        let fc = p.clip(f).unwrap();
        assert!(fc.freeze && (fc.in_point() - 4.0).abs() < 1e-6);
        assert!((p.duration() - 12.0).abs() < 1e-6);
    }

    #[test]
    fn keyframes_survive_split_and_reach_audio() {
        use crate::keys::AnimProp;
        let (mut p, m) = project_with_video(10.0);
        let c = append_media(&mut p, m).unwrap();
        {
            let clip = p.clip_mut(c).unwrap();
            clip.set_key(AnimProp::Volume, 0.0, 1.0);
            clip.set_key(AnimProp::Volume, 8.0, 0.0);
            clip.set_curve_at(0.0, Ease::Linear, None);
            clip.set_key(AnimProp::Brightness, 2.0, 0.5);
        }
        let r = split_clip(&mut p, c, 4.0).unwrap();
        let segs = crate::plan::audio_segments(&p);
        let right = segs.iter().find(|s| s.clip_id == r).unwrap();
        // Halfway between the 1.0 and 0.0 keys, on the right half of the split.
        assert!((right.gain_at(4.0) - 0.5).abs() < 1e-3);
        assert!((right.gain_at(6.0) - 0.25).abs() < 1e-3);
        let left = segs.iter().find(|s| s.clip_id == c).unwrap();
        assert!((left.gain_at(2.0) - 0.75).abs() < 1e-3);
        // The single brightness key stays on the left half only.
        assert_eq!(p.clip(c).unwrap().keys(AnimProp::Brightness).len(), 1);
        assert!(p.clip(r).unwrap().value_at(AnimProp::Brightness, 1.0) == 0.5);
        // Trimming the head shifts keyframes so the motion stays in place.
        trim_start(&mut p, r, 5.0);
        let seg = crate::plan::audio_segments(&p).into_iter().find(|s| s.clip_id == r).unwrap();
        assert!((seg.gain_at(6.0) - 0.25).abs() < 1e-3);
    }
}
