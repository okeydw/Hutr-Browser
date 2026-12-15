use super::*;

#[test]
fn resize_handles_keep_controls_and_drag_surface_free() {
    let frame = Rect::from_min_size(Pos2::ZERO, vec2(850., 560.));
    for (x, y) in [
        (2., 1.),
        (848., 1.),
        (2., 559.),
        (848., 559.),
        (3., 130.),
        (847., 320.),
        (300., 1.),
        (130., 558.),
    ] {
        assert!(resize_edge(frame, pos2(x, y)).is_some());
    }
    for (x, y) in [
        (15., 24.),
        (260., 24.),
        (821., 24.),
        (10., 550.),
        (-1., 230.),
    ] {
        assert!(resize_edge(frame, pos2(x, y)).is_none());
    }
}
