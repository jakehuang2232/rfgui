use super::*;
use crate::transition::{
    AnimationRequest, LayoutField, LayoutTrackRequest, StyleSample, StyleTrackRequest, VisualField,
    VisualTrackRequest,
};
use crate::view::base_component::{DirtyFlags, DirtyPassMask, Element, ElementTrait, Text};

pub(super) struct TransitionHostAdapter<'a> {
    pub(super) registered_channels: &'a FxHashSet<ChannelId>,
    pub(super) claims: &'a mut FxHashMap<TrackKey<TrackTarget>, TransitionPluginId>,
}

impl TransitionHost<TrackTarget> for TransitionHostAdapter<'_> {
    fn is_channel_registered(&self, channel: ChannelId) -> bool {
        self.registered_channels.contains(&channel)
    }

    fn claim_track(
        &mut self,
        plugin_id: TransitionPluginId,
        key: TrackKey<TrackTarget>,
        mode: ClaimMode,
    ) -> bool {
        if let Some(current) = self.claims.get(&key).copied() {
            if current == plugin_id {
                return true;
            }
            if matches!(mode, ClaimMode::Replace) {
                self.claims.insert(key, plugin_id);
                return true;
            }
            return false;
        }
        self.claims.insert(key, plugin_id);
        true
    }

    fn release_track_claim(&mut self, plugin_id: TransitionPluginId, key: TrackKey<TrackTarget>) {
        if self.claims.get(&key).copied() == Some(plugin_id) {
            self.claims.remove(&key);
        }
    }

    fn release_all_claims(&mut self, plugin_id: TransitionPluginId) {
        self.claims.retain(|_, owner| *owner != plugin_id);
    }
}

impl Viewport {
    pub(super) fn is_style_driven_transition_channel(channel: ChannelId) -> bool {
        matches!(
            channel,
            CHANNEL_VISUAL_X
                | CHANNEL_VISUAL_Y
                | CHANNEL_LAYOUT_X
                | CHANNEL_LAYOUT_Y
                | CHANNEL_LAYOUT_WIDTH
                | CHANNEL_LAYOUT_HEIGHT
        ) || StyleField::from_channel_id(channel).is_some()
    }

    pub(super) fn cancel_track_by_owner(&mut self, key: TrackKey<TrackTarget>) -> bool {
        let Some(owner) = self.transitions.transition_claims.get(&key).copied() else {
            return false;
        };
        let mut host = TransitionHostAdapter {
            registered_channels: &self.transitions.transition_channels,
            claims: &mut self.transitions.transition_claims,
        };
        if owner == ScrollTransitionPlugin::BUILTIN_PLUGIN_ID {
            self.transitions
                .scroll_transition_plugin
                .cancel_track(key, &mut host);
            return true;
        }
        if owner == LayoutTransitionPlugin::BUILTIN_PLUGIN_ID {
            self.transitions
                .layout_transition_plugin
                .cancel_track(key, &mut host);
            return true;
        }
        if owner == StyleTransitionPlugin::BUILTIN_PLUGIN_ID {
            self.transitions
                .style_transition_plugin
                .cancel_track(key, &mut host);
            return true;
        }
        if owner == VisualTransitionPlugin::BUILTIN_PLUGIN_ID {
            self.transitions
                .visual_transition_plugin
                .cancel_track(key, &mut host);
            return true;
        }
        self.transitions.transition_claims.remove(&key);
        false
    }

    pub(super) fn cancel_disallowed_transition_tracks(&mut self) -> bool {
        // The allowlist walk visits the whole tree; only style-driven
        // claims consume it, so skip the walk entirely when none are
        // active (the common idle frame).
        let active_keys = self
            .transitions
            .transition_claims
            .keys()
            .copied()
            .filter(|key| Self::is_style_driven_transition_channel(key.channel))
            .collect::<Vec<_>>();
        if active_keys.is_empty() {
            return false;
        }
        let allowlist = crate::view::viewport::transitions_tick::collect_transition_track_allowlist(
            &self.scene.node_arena,
            &self.scene.ui_root_keys,
        );
        let mut canceled = false;
        for key in active_keys {
            if allowlist.contains(&key) {
                continue;
            }
            canceled |= self.cancel_track_by_owner(key);
        }
        canceled
    }

    pub(super) fn present_mode_from_env() -> wgpu::PresentMode {
        let Ok(raw) = std::env::var("RFGUI_PRESENT_MODE") else {
            return wgpu::PresentMode::AutoVsync;
        };
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto_novsync" | "auto-no-vsync" | "no_vsync" | "no-vsync" | "novsync" => {
                wgpu::PresentMode::AutoNoVsync
            }
            "fifo" => wgpu::PresentMode::Fifo,
            "mailbox" => wgpu::PresentMode::Mailbox,
            "immediate" => wgpu::PresentMode::Immediate,
            _ => wgpu::PresentMode::AutoVsync,
        }
    }

    pub(super) fn alpha_mode_from_capabilities(
        alpha_modes: &[wgpu::CompositeAlphaMode],
    ) -> wgpu::CompositeAlphaMode {
        // Premultiplied first: it is what the root target holds, so the frame
        // needs no conversion on the way to the surface.
        for preferred in [
            wgpu::CompositeAlphaMode::PreMultiplied,
            wgpu::CompositeAlphaMode::PostMultiplied,
            wgpu::CompositeAlphaMode::Inherit,
            wgpu::CompositeAlphaMode::Auto,
            wgpu::CompositeAlphaMode::Opaque,
        ] {
            if alpha_modes.contains(&preferred) {
                return preferred;
            }
        }
        wgpu::CompositeAlphaMode::Auto
    }
    fn sync_layout_transition_claims(&mut self) {
        let active_keys = self
            .transitions
            .layout_transition_plugin
            .active_track_keys()
            .into_iter()
            .collect::<FxHashSet<_>>();
        self.transitions.transition_claims.retain(|key, owner| {
            if !matches!(
                key.channel,
                CHANNEL_LAYOUT_X | CHANNEL_LAYOUT_Y | CHANNEL_LAYOUT_WIDTH | CHANNEL_LAYOUT_HEIGHT
            ) {
                return true;
            }
            let _ = owner;
            active_keys.contains(key)
        });
    }

    pub(super) fn start_scroll_track(
        &mut self,
        target: TrackTarget,
        axis: ScrollAxis,
        from: f32,
        to: f32,
    ) -> bool {
        if (to - from).abs() <= 0.001 {
            return false;
        }
        let mut host = TransitionHostAdapter {
            registered_channels: &self.transitions.transition_channels,
            claims: &mut self.transitions.transition_claims,
        };
        if self
            .transitions
            .scroll_transition_plugin
            .start_scroll_track(
                &mut host,
                target,
                axis,
                from,
                to,
                self.transitions.scroll_transition,
            )
            .is_err()
        {
            return false;
        }
        self.request_redraw();
        true
    }

    pub(super) fn cancel_scroll_track(&mut self, target: TrackTarget, axis: ScrollAxis) {
        let key = TrackKey {
            target,
            channel: axis.channel_id(),
        };
        let mut host = TransitionHostAdapter {
            registered_channels: &self.transitions.transition_channels,
            claims: &mut self.transitions.transition_claims,
        };
        self.transitions
            .scroll_transition_plugin
            .cancel_track(key, &mut host);
    }

    fn apply_scroll_sample(
        arena: &mut crate::view::node_arena::NodeArena,
        root_keys: &[crate::view::node_arena::NodeKey],
        target: TrackTarget,
        axis: ScrollAxis,
        value: f32,
    ) -> bool {
        for &root_key in root_keys.iter().rev() {
            if let Some((x, y)) =
                crate::view::viewport::dispatch::get_scroll_offset_by_id(arena, root_key, target)
            {
                let next = match axis {
                    ScrollAxis::X => (value, y),
                    ScrollAxis::Y => (x, value),
                };
                // The content may have become shorter since the scroll began.
                let next = arena
                    .find_by_stable_id(target)
                    .and_then(|key| arena.get(key))
                    .and_then(|node| {
                        let delta = (next.0 - x, next.1 - y);
                        node.element.scroll_destination((x, y), delta)
                    })
                    .unwrap_or(next);
                return crate::view::viewport::dispatch::set_scroll_offset_by_id(
                    arena, root_key, target, next,
                );
            }
        }
        false
    }

    pub(super) fn transition_timing(&mut self, now: Instant) -> (f32, f64) {
        let dt = self
            .transitions
            .last_transition_tick
            .map(|last| (now - last).as_secs_f32())
            .unwrap_or(0.0);
        self.transitions.last_transition_tick = Some(now);
        let epoch = self.transitions.transition_epoch.get_or_insert(now);
        let now_seconds = (now - *epoch).as_secs_f64();
        (dt, now_seconds)
    }

    pub(super) fn run_pre_layout_transitions(&mut self, dt: f32, now_seconds: f64) -> bool {
        let _runtime = self.runtime.enter();
        let mut arena = std::mem::take(&mut self.scene.node_arena);
        let root_keys = self.scene.ui_root_keys.clone();
        let mut layout_requests = Vec::new();
        // Whole-tree walk; only needed when some element queued a request
        // since the last collection (read-only peek: the post-layout
        // collection this frame consumes and clears the flag).
        if crate::view::base_component::transition_requests_pending() {
            for &root_key in &root_keys {
                crate::view::viewport::transitions_tick::take_layout_transition_requests(
                    &mut arena,
                    root_key,
                    &mut layout_requests,
                );
            }
        }
        if !layout_requests.is_empty() {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            for request in layout_requests {
                let _ = self
                    .transitions
                    .layout_transition_plugin
                    .start_layout_track(
                        &mut host,
                        request.target,
                        request.field,
                        request.from,
                        request.to,
                        request.transition,
                    );
            }
        }
        let layout_result = {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            self.transitions.layout_transition_plugin.run_tracks(
                TransitionFrame {
                    dt_seconds: dt,
                    now_seconds,
                },
                &mut host,
            )
        };
        self.sync_layout_transition_claims();
        let mut changed = false;
        let layout_samples = self.transitions.layout_transition_plugin.take_samples();
        for sample in layout_samples {
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::transitions_tick::set_layout_field_by_id(
                    &mut arena,
                    root_key,
                    sample.target,
                    sample.field,
                    sample.value.clone(),
                ) {
                    changed = true;
                    break;
                }
            }
        }
        self.scene.node_arena = arena;
        if layout_result.keep_running {
            self.request_redraw();
        }
        changed || layout_result.keep_running
    }

    pub(super) fn run_post_layout_transitions(
        &mut self,
        dt: f32,
        now_seconds: f64,
    ) -> PostLayoutTransitionResult {
        let _runtime = self.runtime.enter();
        let mut arena = std::mem::take(&mut self.scene.node_arena);
        let root_keys = self.scene.ui_root_keys.clone();
        // Building the live-id set is a whole-tree walk; only needed when
        // the animation plugin holds state that pruning could clear.
        if self.transitions.animation_plugin.has_prunable_targets() {
            let live_node_ids = crate::view::viewport::transitions_tick::collect_node_id_allowlist(
                &arena, &root_keys,
            );
            self.transitions
                .animation_plugin
                .prune_targets(&live_node_ids);
        }
        let mut animation_requests = Vec::new();
        let mut style_requests = Vec::new();
        let mut layout_requests = Vec::new();
        let mut visual_requests = Vec::new();
        // Four whole-tree walks; skip them all when no element queued a
        // request since the last collection. Take-and-clear so a request
        // queued after this point is seen by the next frame.
        if crate::view::base_component::take_transition_requests_pending() {
            for &root_key in &root_keys {
                crate::view::viewport::transitions_tick::take_animation_requests(
                    &mut arena,
                    root_key,
                    &mut animation_requests,
                );
            }
            for &root_key in &root_keys {
                crate::view::viewport::transitions_tick::take_style_transition_requests(
                    &mut arena,
                    root_key,
                    &mut style_requests,
                );
            }
            for &root_key in &root_keys {
                crate::view::viewport::transitions_tick::take_layout_transition_requests(
                    &mut arena,
                    root_key,
                    &mut layout_requests,
                );
            }
            for &root_key in &root_keys {
                crate::view::viewport::transitions_tick::take_visual_transition_requests(
                    &mut arena,
                    root_key,
                    &mut visual_requests,
                );
            }
        }
        for request in animation_requests {
            self.transitions.animation_plugin.start_animator(request);
        }
        if !style_requests.is_empty() {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            for request in style_requests {
                let _ = self.transitions.style_transition_plugin.start_style_track(
                    &mut host,
                    request.target,
                    request.field,
                    request.from,
                    request.to,
                    request.transition,
                );
            }
        }
        if !layout_requests.is_empty() {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            for request in layout_requests {
                let _ = self
                    .transitions
                    .layout_transition_plugin
                    .start_layout_track(
                        &mut host,
                        request.target,
                        request.field,
                        request.from,
                        request.to,
                        request.transition,
                    );
            }
        }
        if !visual_requests.is_empty() {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            for request in visual_requests {
                let _ = self
                    .transitions
                    .visual_transition_plugin
                    .start_visual_track(
                        &mut host,
                        request.target,
                        request.field,
                        request.from,
                        request.to,
                        request.transition,
                    );
            }
        }

        let scroll_result = {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            self.transitions.scroll_transition_plugin.run_tracks(
                TransitionFrame {
                    dt_seconds: dt,
                    now_seconds,
                },
                &mut host,
            )
        };
        let style_result = {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            self.transitions.style_transition_plugin.run_tracks(
                TransitionFrame {
                    dt_seconds: dt,
                    now_seconds,
                },
                &mut host,
            )
        };
        let animation_result = self
            .transitions
            .animation_plugin
            .run_animations(now_seconds);
        let visual_result = {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            self.transitions.visual_transition_plugin.run_tracks(
                TransitionFrame {
                    dt_seconds: dt,
                    now_seconds,
                },
                &mut host,
            )
        };
        let layout_result = {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            self.transitions.layout_transition_plugin.run_tracks(
                TransitionFrame {
                    dt_seconds: dt,
                    now_seconds,
                },
                &mut host,
            )
        };
        self.sync_layout_transition_claims();
        let samples = self.transitions.scroll_transition_plugin.take_samples();
        let mut redraw_changed = false;
        let mut relayout_required = false;
        for sample in samples {
            if Self::apply_scroll_sample(
                &mut arena,
                &root_keys,
                sample.target,
                sample.axis,
                sample.value,
            ) {
                redraw_changed = true;
                relayout_required = true;
            }
        }
        // Before this frame's transition samples, so a running transition
        // still owns a field an animation hands back.
        let (released_changed, released_relayout) = restore_released_animation_fields(
            &mut self.transitions.animation_plugin,
            &mut arena,
            &root_keys,
        );
        redraw_changed |= released_changed;
        relayout_required |= released_relayout;
        let style_samples = self.transitions.style_transition_plugin.take_samples();
        let animation_style_samples = self.transitions.animation_plugin.take_style_samples();
        self.transitions.mark_fading_targets(
            &mut arena,
            &root_keys,
            &style_samples,
            &animation_style_samples,
        );
        let samples = style_samples.iter().chain(&animation_style_samples);
        self.transitions.radius_samples.clear();
        self.transitions.radius_samples.extend(
            samples
                .filter(|sample| sample.field == StyleField::BorderRadius)
                .cloned(),
        );
        for sample in style_samples {
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::transitions_tick::set_style_field_by_id(
                    &mut arena,
                    root_key,
                    sample.target,
                    sample.field,
                    sample.value.clone(),
                ) {
                    redraw_changed = true;
                    if style_field_requires_relayout(sample.field) {
                        relayout_required = true;
                    }
                    break;
                }
            }
        }
        for sample in animation_style_samples {
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::transitions_tick::set_style_field_by_id(
                    &mut arena,
                    root_key,
                    sample.target,
                    sample.field,
                    sample.value.clone(),
                ) {
                    redraw_changed = true;
                    if style_field_requires_relayout(sample.field) {
                        relayout_required = true;
                    }
                    break;
                }
            }
        }
        let visual_samples = self.transitions.visual_transition_plugin.take_samples();
        for sample in visual_samples {
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::transitions_tick::set_visual_field_by_id(
                    &mut arena,
                    root_key,
                    sample.target,
                    sample.field,
                    sample.value.clone(),
                ) {
                    redraw_changed = true;
                    // The offset applies when the element is placed; place
                    // it in this frame, before the property trees read it.
                    relayout_required = true;
                    break;
                }
            }
        }
        let layout_samples = self.transitions.layout_transition_plugin.take_samples();
        for sample in layout_samples {
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::transitions_tick::set_layout_field_by_id(
                    &mut arena,
                    root_key,
                    sample.target,
                    sample.field,
                    sample.value,
                ) {
                    redraw_changed = true;
                    relayout_required = true;
                    break;
                }
            }
        }
        let animation_layout_samples = self.transitions.animation_plugin.take_layout_samples();
        for sample in animation_layout_samples {
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::transitions_tick::set_layout_field_by_id(
                    &mut arena,
                    root_key,
                    sample.target,
                    sample.field,
                    sample.value,
                ) {
                    redraw_changed = true;
                    relayout_required = true;
                    break;
                }
            }
        }
        self.scene.node_arena = arena;
        if scroll_result.keep_running
            || style_result.keep_running
            || animation_result.keep_running
            || visual_result.keep_running
            || layout_result.keep_running
        {
            self.request_redraw();
            self.is_animating = true;
        }
        PostLayoutTransitionResult {
            redraw_changed: redraw_changed
                || scroll_result.keep_running
                || style_result.keep_running
                || animation_result.keep_running
                || visual_result.keep_running
                || layout_result.keep_running,
            relayout_required,
        }
    }

    /// Draws this frame's sampled corner radii again, after a layout that
    /// resolved those of the style.
    pub(super) fn restore_sampled_radii(&mut self) {
        for sample in &self.transitions.radius_samples {
            let arena = &mut self.scene.node_arena;
            let (target, field) = (sample.target, sample.field);
            for &root_key in self.scene.ui_root_keys.iter().rev() {
                if set_style_field_by_id(arena, root_key, target, field, sample.value.clone()) {
                    break;
                }
            }
        }
    }

    pub(super) fn sync_inflight_transition_state(&mut self) -> bool {
        let mut arena = std::mem::take(&mut self.scene.node_arena);
        let root_keys = self.scene.ui_root_keys.clone();
        // Building the live-id set is a whole-tree walk; only needed when
        // the animation plugin holds state that pruning could clear.
        if self.transitions.animation_plugin.has_prunable_targets() {
            let live_node_ids = crate::view::viewport::transitions_tick::collect_node_id_allowlist(
                &arena, &root_keys,
            );
            self.transitions
                .animation_plugin
                .prune_targets(&live_node_ids);
        }
        let now = self.runtime.now();
        let epoch = self.transitions.transition_epoch.get_or_insert(now);
        let frame = TransitionFrame {
            dt_seconds: 0.0,
            now_seconds: (now - *epoch).as_secs_f64(),
        };
        let scroll_result = {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            self.transitions
                .scroll_transition_plugin
                .run_tracks(frame, &mut host)
        };
        let style_result = {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            self.transitions
                .style_transition_plugin
                .run_tracks(frame, &mut host)
        };
        let animation_result = self
            .transitions
            .animation_plugin
            .run_animations(frame.now_seconds);
        let visual_result = {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            self.transitions
                .visual_transition_plugin
                .run_tracks(frame, &mut host)
        };
        let layout_result = {
            let mut host = TransitionHostAdapter {
                registered_channels: &self.transitions.transition_channels,
                claims: &mut self.transitions.transition_claims,
            };
            self.transitions
                .layout_transition_plugin
                .run_tracks(frame, &mut host)
        };
        self.sync_layout_transition_claims();

        let mut changed = false;
        for sample in self.transitions.scroll_transition_plugin.take_samples() {
            changed |= Self::apply_scroll_sample(
                &mut arena,
                &root_keys,
                sample.target,
                sample.axis,
                sample.value,
            );
        }
        changed |= restore_released_animation_fields(
            &mut self.transitions.animation_plugin,
            &mut arena,
            &root_keys,
        )
        .0;
        for sample in self.transitions.style_transition_plugin.take_samples() {
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::transitions_tick::set_style_field_by_id(
                    &mut arena,
                    root_key,
                    sample.target,
                    sample.field,
                    sample.value.clone(),
                ) {
                    changed = true;
                    break;
                }
            }
        }
        for sample in self.transitions.animation_plugin.take_style_samples() {
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::transitions_tick::set_style_field_by_id(
                    &mut arena,
                    root_key,
                    sample.target,
                    sample.field,
                    sample.value.clone(),
                ) {
                    changed = true;
                    break;
                }
            }
        }
        for sample in self.transitions.visual_transition_plugin.take_samples() {
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::transitions_tick::set_visual_field_by_id(
                    &mut arena,
                    root_key,
                    sample.target,
                    sample.field,
                    sample.value,
                ) {
                    changed = true;
                    break;
                }
            }
        }
        for sample in self.transitions.layout_transition_plugin.take_samples() {
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::transitions_tick::set_layout_field_by_id(
                    &mut arena,
                    root_key,
                    sample.target,
                    sample.field,
                    sample.value,
                ) {
                    changed = true;
                    break;
                }
            }
        }
        for sample in self.transitions.animation_plugin.take_layout_samples() {
            for &root_key in root_keys.iter().rev() {
                if crate::view::viewport::transitions_tick::set_layout_field_by_id(
                    &mut arena,
                    root_key,
                    sample.target,
                    sample.field,
                    sample.value,
                ) {
                    changed = true;
                    break;
                }
            }
        }
        self.scene.node_arena = arena;

        changed
            || scroll_result.keep_running
            || style_result.keep_running
            || animation_result.keep_running
            || visual_result.keep_running
            || layout_result.keep_running
    }
}

impl TransitionRuntime {
    /// Tells the elements whose opacity is in the middle of a transition or
    /// an animation, and the ones for which that is over.
    fn mark_fading_targets(
        &mut self,
        arena: &mut crate::view::node_arena::NodeArena,
        root_keys: &[crate::view::node_arena::NodeKey],
        transitioned: &[StyleSample],
        animated: &[StyleSample],
    ) {
        let opacity = StyleField::Opacity;
        let transitioned = transitioned.iter().filter(|sample| {
            let plugin = &self.style_transition_plugin;
            sample.field == opacity && plugin.is_running(sample.target, opacity)
        });
        let animated = animated.iter().filter(|sample| {
            sample.field == opacity && self.animation_plugin.is_running(sample.target)
        });
        let fading: FxHashSet<_> = transitioned
            .chain(animated)
            .map(|sample| sample.target)
            .collect();
        let over = self.fading_targets.difference(&fading);
        let over = over.map(|&target| (target, false));
        for (target, is_fading) in over.chain(fading.iter().map(|&target| (target, true))) {
            let mut roots = root_keys.iter().rev();
            let key = roots.find_map(|&root| find_active_transition_target(arena, root, target));
            if let Some(key) = key {
                set_opacity_is_animating(arena, key, is_fading);
            }
        }
        self.fading_targets = fading;
    }
}

fn set_opacity_is_animating(
    arena: &mut crate::view::node_arena::NodeArena,
    key: crate::view::node_arena::NodeKey,
    is_animating: bool,
) {
    let is_marked = |element: &dyn ElementTrait| element.opacity_is_animating() == is_animating;
    if arena
        .get(key)
        .is_none_or(|node| is_marked(node.element.as_ref()))
    {
        return;
    }
    arena.mutate_element_with_invalidation(key, |element, cx| {
        let element = element.as_any_mut();
        if let Some(text) = element.downcast_mut::<Text>() {
            text.set_opacity_is_animating(is_animating);
        } else if let Some(element) = element.downcast_mut::<Element>() {
            element.set_opacity_is_animating(is_animating);
        }
        cx.invalidate(DirtyPassMask::COMPOSITE);
    });
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct LayoutTransitionSnapshotSeed {
    pub layout_x: f32,
    pub layout_y: f32,
    pub flow_x: f32,
    pub flow_y: f32,
    pub layout_width: f32,
    pub layout_height: f32,
    pub parent_layout_x: f32,
    pub parent_layout_y: f32,
}

pub(crate) fn collect_layout_transition_snapshots(
    arena: &crate::view::node_arena::NodeArena,
    root_keys: &[crate::view::node_arena::NodeKey],
) -> FxHashMap<u64, LayoutTransitionSnapshotSeed> {
    let mut out = FxHashMap::default();

    fn walk(
        arena: &crate::view::node_arena::NodeArena,
        key: crate::view::node_arena::NodeKey,
        parent_layout_x: f32,
        parent_layout_y: f32,
        out: &mut FxHashMap<u64, LayoutTransitionSnapshotSeed>,
    ) {
        let Some(node) = arena.get(key) else { return };
        let snapshot = node.element.box_model_snapshot();
        let can_seed_snapshot = node
            .element
            .as_any()
            .downcast_ref::<Element>()
            .map(Element::can_seed_layout_transition_snapshot)
            .unwrap_or(true);
        let (flow_x, flow_y) = node
            .element
            .as_any()
            .downcast_ref::<Element>()
            .map(Element::layout_flow_origin)
            .unwrap_or((snapshot.x, snapshot.y));
        if can_seed_snapshot {
            out.insert(
                node.element.stable_id(),
                LayoutTransitionSnapshotSeed {
                    layout_x: snapshot.x,
                    layout_y: snapshot.y,
                    flow_x,
                    flow_y,
                    layout_width: snapshot.width,
                    layout_height: snapshot.height,
                    parent_layout_x,
                    parent_layout_y,
                },
            );
        }

        let (next_parent_x, next_parent_y) = node
            .element
            .as_any()
            .downcast_ref::<Element>()
            .map(Element::child_layout_origin)
            .unwrap_or((snapshot.x, snapshot.y));

        let children: Vec<_> = node.children.clone();
        drop(node);
        for child_key in children {
            walk(arena, child_key, next_parent_x, next_parent_y, out);
        }
    }

    for &root_key in root_keys {
        walk(arena, root_key, 0.0, 0.0, &mut out);
    }

    out
}

pub(crate) fn seed_layout_transition_snapshots(
    arena: &mut crate::view::node_arena::NodeArena,
    root_keys: &[crate::view::node_arena::NodeKey],
    snapshots: &FxHashMap<u64, LayoutTransitionSnapshotSeed>,
) {
    fn apply(
        arena: &mut crate::view::node_arena::NodeArena,
        key: crate::view::node_arena::NodeKey,
        snapshots: &FxHashMap<u64, LayoutTransitionSnapshotSeed>,
    ) {
        let _ = arena.with_element_taken(key, |element, arena| {
            if let Some(seed) = snapshots.get(&element.stable_id()) {
                if let Some(el) = element.as_any_mut().downcast_mut::<Element>() {
                    el.seed_layout_transition_snapshot(
                        seed.layout_x,
                        seed.layout_y,
                        seed.flow_x,
                        seed.flow_y,
                        seed.layout_width,
                        seed.layout_height,
                        seed.parent_layout_x,
                        seed.parent_layout_y,
                    );
                }
            }
            let children: Vec<_> = element.children().to_vec();
            for child_key in children {
                apply(arena, child_key, snapshots);
            }
        });
    }

    for &root_key in root_keys {
        apply(arena, root_key, snapshots);
    }
}

pub(crate) fn take_style_transition_requests(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    out: &mut Vec<StyleTrackRequest>,
) {
    let _ = arena.with_element_taken_ref(root_key, |element, arena| {
        let children: Vec<_> = element.children().to_vec();
        for child_key in children.into_iter().rev() {
            take_style_transition_requests(arena, child_key, out);
        }
        out.extend(element.take_style_transition_requests());
    });
}

pub(crate) fn take_animation_requests(
    arena: &mut crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    out: &mut Vec<AnimationRequest>,
) {
    let _ = arena.with_element_taken(root_key, |element, arena| {
        let children: Vec<_> = element.children().to_vec();
        for child_key in children.into_iter().rev() {
            take_animation_requests(arena, child_key, out);
        }
        out.extend(element.take_animation_requests());
    });
}

pub(crate) fn take_layout_transition_requests(
    arena: &mut crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    out: &mut Vec<LayoutTrackRequest>,
) {
    let _ = arena.with_element_taken(root_key, |element, arena| {
        let children: Vec<_> = element.children().to_vec();
        for child_key in children.into_iter().rev() {
            take_layout_transition_requests(arena, child_key, out);
        }
        out.extend(element.take_layout_transition_requests());
    });
}

pub(crate) fn take_visual_transition_requests(
    arena: &mut crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    out: &mut Vec<VisualTrackRequest>,
) {
    let _ = arena.with_element_taken(root_key, |element, arena| {
        let children: Vec<_> = element.children().to_vec();
        for child_key in children.into_iter().rev() {
            take_visual_transition_requests(arena, child_key, out);
        }
        out.extend(element.take_visual_transition_requests());
    });
}

pub(crate) fn collect_transition_track_allowlist(
    arena: &crate::view::node_arena::NodeArena,
    root_keys: &[crate::view::node_arena::NodeKey],
) -> FxHashSet<TrackKey<TrackTarget>> {
    let mut out = FxHashSet::default();

    fn walk(
        arena: &crate::view::node_arena::NodeArena,
        key: crate::view::node_arena::NodeKey,
        out: &mut FxHashSet<TrackKey<TrackTarget>>,
    ) {
        let Some(node) = arena.get(key) else { return };
        let channels = if let Some(element) = node.element.as_any().downcast_ref::<Element>() {
            element.active_transition_channels()
        } else if let Some(text) = node.element.as_any().downcast_ref::<Text>() {
            text.active_transition_channels()
        } else {
            Vec::new()
        };
        for channel in channels {
            out.insert(TrackKey {
                target: node.element.stable_id(),
                channel,
            });
        }
        let child_count = node.children.len();
        drop(node);
        for index in 0..child_count {
            let Some(child_key) = arena.child_key_at(key, index) else {
                break;
            };
            walk(arena, child_key, out);
        }
    }

    for &root_key in root_keys {
        walk(arena, root_key, &mut out);
    }

    out
}

pub(crate) fn collect_node_id_allowlist(
    arena: &crate::view::node_arena::NodeArena,
    root_keys: &[crate::view::node_arena::NodeKey],
) -> FxHashSet<u64> {
    let mut out = FxHashSet::default();

    fn walk(
        arena: &crate::view::node_arena::NodeArena,
        key: crate::view::node_arena::NodeKey,
        out: &mut FxHashSet<u64>,
    ) {
        let Some(node) = arena.get(key) else { return };
        out.insert(node.element.stable_id());
        let child_count = node.children.len();
        drop(node);
        for index in 0..child_count {
            let Some(child_key) = arena.child_key_at(key, index) else {
                break;
            };
            walk(arena, child_key, out);
        }
    }

    for &root_key in root_keys {
        walk(arena, root_key, &mut out);
    }

    out
}

pub(crate) fn reconcile_transition_runtime_state(
    arena: &mut crate::view::node_arena::NodeArena,
    root_keys: &[crate::view::node_arena::NodeKey],
    active_channels_by_node: &FxHashMap<u64, FxHashSet<ChannelId>>,
) -> bool {
    // Read-only census first: taking an element out records a mutation,
    // which would invalidate every retained observation of the whole tree.
    fn collect_stale(
        arena: &crate::view::node_arena::NodeArena,
        key: crate::view::node_arena::NodeKey,
        active_channels_by_node: &FxHashMap<u64, FxHashSet<ChannelId>>,
        stale: &mut Vec<crate::view::node_arena::NodeKey>,
    ) {
        let Some(node) = arena.get(key) else {
            return;
        };
        let element = node.element.as_ref();
        if element
            .as_any()
            .downcast_ref::<Element>()
            .is_some_and(|el| {
                el.has_stale_transition_runtime_state(
                    active_channels_by_node.get(&element.stable_id()),
                )
            })
        {
            stale.push(key);
        }
        for &child_key in element.children() {
            collect_stale(arena, child_key, active_channels_by_node, stale);
        }
    }

    let mut stale = Vec::new();
    for &root_key in root_keys {
        collect_stale(arena, root_key, active_channels_by_node, &mut stale);
    }
    let mut changed = false;
    for key in stale {
        changed |= arena
            .mutate_element_with_invalidation(key, |element, cx| {
                let node_id = element.stable_id();
                let el = element.as_any_mut().downcast_mut::<Element>()?;
                let changed =
                    el.reconcile_transition_runtime_state(active_channels_by_node.get(&node_id));
                if changed {
                    cx.invalidate(element.local_dirty_flags());
                }
                Some(changed)
            })
            .flatten()
            .unwrap_or(false);
    }
    changed
}

pub(super) fn active_channels_by_node(
    claims: &FxHashMap<TrackKey<TrackTarget>, TransitionPluginId>,
) -> FxHashMap<u64, FxHashSet<ChannelId>> {
    let mut active = FxHashMap::<u64, FxHashSet<ChannelId>>::default();
    for key in claims.keys() {
        active.entry(key.target).or_default().insert(key.channel);
    }
    active
}

pub(crate) fn set_style_field_by_id(
    arena: &mut crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    stable_id: u64,
    field: StyleField,
    value: StyleValue,
) -> bool {
    set_arena_dirty_style_field_by_id(arena, root_key, stable_id, field, &value)
}

/// Hands the fields animations stopped writing back to their elements'
/// own style. Returns whether anything changed and whether that needs a
/// relayout.
fn restore_released_animation_fields(
    plugin: &mut AnimationPlugin,
    arena: &mut crate::view::node_arena::NodeArena,
    root_keys: &[crate::view::node_arena::NodeKey],
) -> (bool, bool) {
    let mut changed = false;
    let mut relayout_required = false;
    for (target, field) in plugin.take_released_style_fields() {
        for &root_key in root_keys.iter().rev() {
            if restore_style_field_by_id(arena, root_key, target, field) {
                changed = true;
                relayout_required |= style_field_requires_relayout(field);
                break;
            }
        }
    }
    for (target, field) in plugin.take_released_layout_fields() {
        for &root_key in root_keys.iter().rev() {
            if restore_layout_field_by_id(arena, root_key, target, field) {
                changed = true;
                relayout_required = true;
                break;
            }
        }
    }
    (changed, relayout_required)
}

fn restore_style_field_by_id(
    arena: &mut crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    stable_id: u64,
    field: StyleField,
) -> bool {
    let Some(target_key) = find_active_transition_target(arena, root_key, stable_id) else {
        return false;
    };
    let Some(value) = arena.get(target_key).and_then(|node| {
        node.element
            .as_any()
            .downcast_ref::<Element>()
            .map(|element| element.computed_style_value(field))
    }) else {
        return false;
    };
    let restored = set_arena_dirty_style_field_by_id(arena, root_key, stable_id, field, &value);
    if restored && field == StyleField::Color {
        // The descendants go back to the color their own cascade gives them.
        pass_inherited_color(arena, target_key, None);
    }
    restored
}

/// Passes an Element's animated `color` to the Text it colors: descendants
/// that inherit it, through Elements that do not set a color of their own.
/// `None` hands them back their inherited color.
fn pass_inherited_color(
    arena: &mut crate::view::node_arena::NodeArena,
    key: crate::view::node_arena::NodeKey,
    color: Option<crate::style::Color>,
) {
    for child in arena.children_of(key) {
        let mut descend = false;
        arena.mutate_element_classified(child, |element| {
            if let Some(text) = element.as_any_mut().downcast_mut::<Text>() {
                return text.classify_change(|text| text.set_inherited_color_override(color));
            }
            descend = element
                .as_any()
                .downcast_ref::<Element>()
                .is_some_and(|element| {
                    !element.sets_text_cascade_property(crate::style::PropertyId::Color)
                });
            None
        });
        if descend {
            pass_inherited_color(arena, child, color);
        }
    }
}

fn restore_layout_field_by_id(
    arena: &mut crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    node_id: u64,
    field: LayoutField,
) -> bool {
    let Some(target_key) = find_active_transition_target(arena, root_key, node_id) else {
        return false;
    };

    arena
        .mutate_element_with_invalidation(target_key, |element, cx| {
            let Some(element) = element.as_any_mut().downcast_mut::<Element>() else {
                return false;
            };
            match field {
                LayoutField::Width => element.clear_layout_transition_width(),
                LayoutField::Height => element.clear_layout_transition_height(),
                LayoutField::X | LayoutField::Y => return false,
            }
            cx.invalidate(DirtyFlags::ALL);
            true
        })
        .unwrap_or(false)
}

fn find_active_transition_target(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    stable_id: u64,
) -> Option<crate::view::node_arena::NodeKey> {
    if let Some(indexed_key) = arena.find_by_stable_id(stable_id)
        && arena.root_for(indexed_key) == root_key
    {
        return Some(indexed_key);
    }

    fn walk(
        arena: &crate::view::node_arena::NodeArena,
        key: crate::view::node_arena::NodeKey,
        stable_id: u64,
    ) -> Option<crate::view::node_arena::NodeKey> {
        let node = arena.get(key)?;
        if node.element.stable_id() == stable_id {
            return Some(key);
        }
        let children = node.children.clone();
        drop(node);
        children
            .into_iter()
            .find_map(|child| walk(arena, child, stable_id))
    }

    walk(arena, root_key, stable_id)
}

fn set_arena_dirty_style_field_by_id(
    arena: &mut crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    stable_id: u64,
    field: StyleField,
    value: &StyleValue,
) -> bool {
    let Some(target_key) = find_active_transition_target(arena, root_key, stable_id) else {
        return false;
    };
    if let (StyleField::Opacity, StyleValue::Scalar(opacity)) = (field, value) {
        return set_opacity_sample(arena, target_key, *opacity);
    }
    if !matches!(
        (field, value),
        (StyleField::BackgroundColor, StyleValue::Color(_))
            | (StyleField::Color, StyleValue::Color(_))
            | (StyleField::BorderTopColor, StyleValue::Color(_))
            | (StyleField::BorderRightColor, StyleValue::Color(_))
            | (StyleField::BorderBottomColor, StyleValue::Color(_))
            | (StyleField::BorderLeftColor, StyleValue::Color(_))
            | (StyleField::BorderRadius, StyleValue::CornerRadii(_))
            | (StyleField::BoxShadow, StyleValue::BoxShadow(_))
            | (StyleField::Backdrop, StyleValue::Backdrop(_))
            | (StyleField::Transform, StyleValue::Transform(_))
            | (StyleField::Transform, StyleValue::TransformProgress { .. })
            | (StyleField::TransformOrigin, StyleValue::TransformOrigin(_))
            | (
                StyleField::TransformOrigin,
                StyleValue::TransformOriginProgress { .. }
            )
    ) && !(field.is_box_length() && matches!(value, StyleValue::Length(_)))
    {
        return false;
    }

    if arena
        .get(target_key)
        .is_some_and(|node| node.element.as_any().is::<Text>())
    {
        let mut applied = false;
        arena.mutate_element_classified(target_key, |element| {
            let text = element.as_any_mut().downcast_mut::<Text>()?;
            text.classify_change(|text| applied = text.set_style_transition_sample(field, value))
        });
        return applied;
    }
    let applied = arena
        .mutate_element_with_invalidation(target_key, |element, cx| {
            let Some(element) = element.as_any_mut().downcast_mut::<Element>() else {
                return false;
            };
            if element.draws_style_value(field, value) {
                // A track that waits out its delay writes the same value
                // every frame.
                return true;
            }
            match (field, value) {
                (StyleField::BackgroundColor, StyleValue::Color(color)) => {
                    element.set_background_color_value_with_invalidation(*color, cx);
                }
                (StyleField::Color, StyleValue::Color(color)) => {
                    element.set_foreground_color_with_invalidation(*color, cx);
                }
                (StyleField::BorderTopColor, StyleValue::Color(color)) => {
                    element.set_border_top_color_with_invalidation(*color, cx);
                }
                (StyleField::BorderRightColor, StyleValue::Color(color)) => {
                    element.set_border_right_color_with_invalidation(*color, cx);
                }
                (StyleField::BorderBottomColor, StyleValue::Color(color)) => {
                    element.set_border_bottom_color_with_invalidation(*color, cx);
                }
                (StyleField::BorderLeftColor, StyleValue::Color(color)) => {
                    element.set_border_left_color_with_invalidation(*color, cx);
                }
                (StyleField::BorderRadius, StyleValue::CornerRadii(radii)) => {
                    element.set_border_radii_sample_with_invalidation(*radii, cx);
                }
                (StyleField::BoxShadow, StyleValue::BoxShadow(box_shadows)) => {
                    element.set_box_shadows_with_invalidation(box_shadows.clone(), cx);
                }
                (StyleField::Backdrop, StyleValue::Backdrop(backdrop)) => {
                    element.set_backdrop_sample_with_invalidation(backdrop, cx);
                }
                (StyleField::Transform, StyleValue::Transform(transform)) => {
                    element.set_transform_value_with_invalidation(transform.clone(), cx);
                }
                (StyleField::Transform, StyleValue::TransformProgress { from, to, progress }) => {
                    element.set_transform_progress_value_with_invalidation(
                        from.clone(),
                        to.clone(),
                        *progress,
                        cx,
                    );
                }
                (StyleField::TransformOrigin, StyleValue::TransformOrigin(transform_origin)) => {
                    element.set_transform_origin_value_with_invalidation(*transform_origin, cx);
                }
                (
                    StyleField::TransformOrigin,
                    StyleValue::TransformOriginProgress { from, to, progress },
                ) => {
                    element.set_transform_origin_progress_value_with_invalidation(
                        *from, *to, *progress, cx,
                    );
                }
                (field, StyleValue::Length(length)) => {
                    return element.set_box_length_sample_with_invalidation(field, *length, cx);
                }
                _ => {
                    return false;
                }
            }
            true
        })
        .unwrap_or(false);
    // An Element draws no text of its own: its animated color shows in the
    // Text that inherits it.
    if applied
        && let (StyleField::Color, StyleValue::Color(color)) = (field, value)
        && arena
            .get(target_key)
            .is_some_and(|node| node.element.as_any().is::<Element>())
    {
        pass_inherited_color(arena, target_key, Some(*color));
    }
    applied
}

/// Writes one sampled opacity of a running track. Only drawing reads the
/// value, so what was recorded stays unless the effect node comes or goes.
/// Returns whether the field applies.
fn set_opacity_sample(
    arena: &mut crate::view::node_arena::NodeArena,
    key: crate::view::node_arena::NodeKey,
    opacity: f32,
) -> bool {
    use crate::view::compositor::property_tree::effect_opacity;
    use crate::view::node_arena::NodeChange;
    let change = arena.with_element_taken_classified(key, |element, _| {
        let has_effect = effect_opacity(element.as_ref()).is_some();
        let old = element.retained_paint_properties().opacity;
        let any = element.as_any_mut();
        if let Some(text) = any.downcast_mut::<Text>() {
            text.set_opacity(opacity);
        } else if let Some(element) = any.downcast_mut::<Element>() {
            // A track that waits out its delay writes the same value every
            // frame.
            if old != opacity {
                element.set_opacity(opacity);
            }
        } else {
            return (None, None);
        }
        let change = if old == opacity {
            None
        } else if effect_opacity(element.as_ref()).is_some() == has_effect {
            Some(NodeChange::Move)
        } else {
            Some(NodeChange::Mutation)
        };
        // Marking it dirty below notes the change.
        (Some(change), None)
    });
    let Some(change) = change.flatten() else {
        return false;
    };
    let flags = DirtyPassMask::PAINT.union(DirtyPassMask::COMPOSITE);
    match change {
        Some(NodeChange::Move) => arena.mark_moved_dirty(key, flags),
        Some(_) => arena.mark_dirty(key, flags),
        None => return true,
    }
    arena.repair_cached_subtree_dirty_ancestors(key);
    true
}

pub(crate) fn set_layout_field_by_id(
    arena: &mut crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    node_id: u64,
    field: LayoutField,
    value: f32,
) -> bool {
    let Some(target_key) = find_active_transition_target(arena, root_key, node_id) else {
        return false;
    };

    arena
        .mutate_element_with_invalidation(target_key, |element, cx| {
            let Some(element) = element.as_any_mut().downcast_mut::<Element>() else {
                return false;
            };
            match field {
                LayoutField::Width => element.set_layout_transition_width(value),
                LayoutField::Height => element.set_layout_transition_height(value),
                LayoutField::X | LayoutField::Y => return false,
            }
            cx.invalidate(DirtyFlags::ALL);
            true
        })
        .unwrap_or(false)
}

#[allow(dead_code)]
fn set_layout_field_by_id_inner(
    root: &mut dyn ElementTrait,
    arena: &mut crate::view::node_arena::NodeArena,
    node_id: u64,
    field: LayoutField,
    value: f32,
) -> bool {
    if root.stable_id() == node_id {
        if let Some(element) = root.as_any_mut().downcast_mut::<Element>() {
            match field {
                LayoutField::Width => element.set_layout_transition_width(value),
                LayoutField::Height => element.set_layout_transition_height(value),
                LayoutField::X | LayoutField::Y => return false,
            }
            return true;
        }
        return false;
    }
    let children: Vec<_> = root.children().to_vec();
    for child_key in children {
        if set_layout_field_by_id(arena, child_key, node_id, field, value) {
            if let Some(element) = root.as_any_mut().downcast_mut::<Element>() {
                element.mark_layout_dirty();
            }
            return true;
        }
    }
    false
}

pub(crate) fn set_visual_field_by_id(
    arena: &mut crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    node_id: u64,
    field: VisualField,
    value: f32,
) -> bool {
    let Some(target_key) = find_active_transition_target(arena, root_key, node_id) else {
        return false;
    };

    arena
        .mutate_element_with_invalidation(target_key, |element, cx| {
            let Some(element) = element.as_any_mut().downcast_mut::<Element>() else {
                return false;
            };
            match field {
                VisualField::X => element.set_layout_transition_x(value),
                VisualField::Y => element.set_layout_transition_y(value),
            }
            cx.invalidate(DirtyPassMask::RUNTIME);
            return true;
        })
        .unwrap_or(false)
}
