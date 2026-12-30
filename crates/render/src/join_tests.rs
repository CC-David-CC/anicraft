//! Fills of one merged drawing join without a seam (ADR 0138, issue #182): where two of them
//! share an edge, nothing below shows through it.

use super::*;
use anicraft_doc::{ElementId, LayerId};
use anicraft_geom::Path;
use std::sync::Arc;

fn item(path: Path, color: Rgba, joins: bool) -> DisplayItem {
    DisplayItem {
        joins,
        path: Arc::new(path),
        transform: Affine::IDENTITY,
        fill: Some(Paint::Solid(color)),
        stroke: None,
        fill_rule: FillRule::NonZero,
        color: ColorTransform::IDENTITY,
        layer: LayerId(0),
        element: ElementId(0),
        outline: None,
        clip: None,
        masks: None,
        guide: false,
        group: None,
        image: None,
        smooth: true,
        warp: None,
    }
}

const RED: Rgba = Rgba::new(1.0, 0.0, 0.0, 1.0);
const BLUE: Rgba = Rgba::new(0.0, 0.0, 1.0, 1.0);

/// The two halves of an 80 × 80 square cut by a curve from its top to its bottom (and by a
/// slanted line across the left half: three fills, as the merge leaves them).
fn halves(joins: bool, left: Rgba, right: Rgba) -> Vec<DisplayItem> {
    let v = Vec2::new;
    let mut a = Path::new();
    a.move_to(v(0.0, 0.0));
    a.line_to(v(40.0, 0.0));
    a.cubic_to(v(63.0, 25.0), v(17.0, 55.0), v(40.0, 80.0));
    a.line_to(v(0.0, 80.0));
    a.close();
    let mut b = Path::new();
    b.move_to(v(40.0, 0.0));
    b.line_to(v(80.0, 0.0));
    b.line_to(v(80.0, 80.0));
    b.line_to(v(40.0, 80.0));
    b.cubic_to(v(17.0, 55.0), v(63.0, 25.0), v(40.0, 0.0));
    b.close();
    vec![item(a, left, false), item(b, right, joins)]
}

fn draw(items: Vec<DisplayItem>, transform: Affine, background: Option<Rgba>) -> Pixmap {
    let dl = DisplayList { items, ..Default::default() };
    render(&dl, &View { transform, width: 100, height: 100, background }).unwrap().0
}

/// The view the tests look through: off the pixel grid, turned a little, so the shared edge
/// crosses pixels every way.
fn askew() -> Affine {
    Affine::translate(10.3, 9.7).mul(&Affine::rotate(0.07))
}

/// The most green in any pixel well inside the square: the white background showing through
/// red and blue.
fn leak(pm: &Pixmap) -> f32 {
    let mut worst = 0.0f32;
    for y in 22..78 {
        for x in 22..78 {
            worst = worst.max(pm.pixel(x, y).unwrap()[1]);
        }
    }
    worst
}

#[test]
fn joined_fills_hide_what_is_below_along_their_shared_edge() {
    let apart = leak(&draw(halves(false, RED, BLUE), askew(), Some(Rgba::WHITE)));
    let joined = leak(&draw(halves(true, RED, BLUE), askew(), Some(Rgba::WHITE)));
    // Drawn one over the other, the edge lets up to a quarter of the background through.
    assert!(apart > 0.1, "the picture has a seam to hide: {apart}");
    assert!(joined < apart / 50.0, "joined {joined}, apart {apart}");
}

#[test]
fn joined_fills_keep_their_opacity_along_the_edge() {
    // Two half-transparent fills side by side are half-transparent everywhere, the edge too
    // (one over the other, the edge would be denser where both cover a pixel).
    let half = |c: Rgba| Rgba::new(c.r, c.g, c.b, 0.5);
    let pm = draw(halves(true, half(RED), half(BLUE)), askew(), None);
    for y in 22..78 {
        for x in 22..78 {
            let a = pm.pixel(x, y).unwrap()[3];
            assert!((a - 0.5).abs() < 0.01, "({x}, {y}): {a}");
        }
    }
}

#[test]
fn a_joined_fill_lying_over_another_is_drawn_over_it() {
    // Not side by side (a shape moved onto another and not merged yet): wherever one of them
    // covers a pixel whole the picture is the one drawn one over the other, exactly.
    let pair = |joins: bool| {
        let under = item(Path::rect(5.25, 5.5, 70.0, 60.0), Rgba::new(1.0, 0.0, 0.0, 0.8), false);
        let over = item(Path::ellipse(40.0, 36.0, 21.3, 17.7), Rgba::new(0.0, 0.0, 1.0, 0.6), joins);
        draw(vec![under, over], Affine::IDENTITY, Some(Rgba::WHITE))
    };
    let (joined, apart) = (pair(true), pair(false));
    let worst = joined.data.iter().zip(&apart.data).flat_map(|(a, b)| a.iter().zip(b).map(|(x, y)| (x - y).abs())).fold(0.0f32, f32::max);
    assert!(worst < 1e-5, "{worst}");
}

#[test]
fn a_stroke_between_two_fills_keeps_them_apart() {
    // The first fill's stroke is drawn between the two fills, so they can't be added up.
    let mut items = halves(true, RED, BLUE);
    items[0].stroke = Some(anicraft_doc::Stroke::new(Rgba::BLACK, 2.0));
    let dl = DisplayList { items, ..Default::default() };
    assert_eq!(joined_runs(&dl), vec![0, 0]);
    // Three in a row are one run; a fill in another clip or group is not of it.
    let third = || item(Path::rect(80.0, 0.0, 10.0, 80.0), RED, true);
    let mut items = halves(true, RED, BLUE);
    items.push(third());
    let dl = DisplayList { items, ..Default::default() };
    let runs = joined_runs(&dl);
    assert!(runs[0] != 0 && runs[0] == runs[1] && runs[1] == runs[2], "{runs:?}");
    let mut items = halves(true, RED, BLUE);
    items.push(DisplayItem { group: Some(0), ..third() });
    let dl = DisplayList { items, ..Default::default() };
    let runs = joined_runs(&dl);
    assert!(runs[0] != 0 && runs[0] == runs[1] && runs[2] == 0, "{runs:?}");
}

#[test]
fn a_mask_of_joined_fills_reveals_along_their_shared_edge() {
    // The two halves as a mask layer's artwork over a white square: all of it shows.
    let reveal = |joins: bool| {
        let mut items = vec![DisplayItem { clip: Some(0), ..item(Path::rect(0.0, 0.0, 80.0, 80.0), Rgba::WHITE, false) }];
        items.extend(halves(joins, RED, BLUE).into_iter().map(|i| DisplayItem { masks: Some(0), ..i }));
        let dl = DisplayList { items, clip_parents: vec![None], ..Default::default() };
        let pm = render(&dl, &View { transform: askew(), width: 100, height: 100, background: None }).unwrap().0;
        let mut least = 1.0f32;
        for y in 22..78 {
            for x in 22..78 {
                least = least.min(pm.pixel(x, y).unwrap()[3]);
            }
        }
        least
    };
    assert!(reveal(false) < 0.9, "apart, the mask has a seam: {}", reveal(false));
    assert!(reveal(true) > 0.995, "{}", reveal(true));
}

#[test]
fn joined_fills_fade_together_in_a_group() {
    // Inside a symbol instance at half opacity the edge is as opaque as the rest.
    let mut items = halves(true, RED, BLUE);
    for i in &mut items {
        i.group = Some(0);
    }
    let groups = vec![anicraft_doc::Group { parent: None, alpha: 0.5, blend: BlendMode::Normal, filters: Arc::from(Vec::new()), clip: None }];
    let dl = DisplayList { items, groups, ..Default::default() };
    let pm = render(&dl, &View { transform: askew(), width: 100, height: 100, background: None }).unwrap().0;
    for y in 22..78 {
        for x in 22..78 {
            let a = pm.pixel(x, y).unwrap()[3];
            assert!((a - 0.5).abs() < 0.01, "({x}, {y}): {a}");
        }
    }
}

fn faded_half() -> Vec<anicraft_doc::Group> {
    vec![anicraft_doc::Group { parent: None, alpha: 0.5, blend: BlendMode::Normal, filters: Arc::from(Vec::new()), clip: None }]
}

#[test]
fn a_stroke_piece_does_not_join_the_fill_it_overlaps() {
    // A raw stroke's inner half lies over its own fill, not beside it: a run would add the two
    // up side by side and count the overlap twice. So the stroke is drawn over the fill, as a
    // single paint is outside a group.
    let mut items = halves(true, RED, BLUE);
    items[1].fill = None;
    items[1].stroke = Some(anicraft_doc::Stroke::new(BLUE, 2.0));
    let dl = DisplayList { items, ..Default::default() };
    assert_eq!(joined_runs(&dl), [0, 0]);
}

#[test]
fn stroke_pieces_join_each_other_only_in_a_faded_group() {
    // Stroke-only pieces of one outline join in a faded group (their overlaps are united
    // there), and nowhere else: unfaded, each is drawn over what is below.
    let strokes = |group: Option<u32>| {
        let mut items = halves(true, RED, BLUE);
        for i in &mut items {
            i.fill = None;
            i.stroke = Some(anicraft_doc::Stroke::new(BLUE, 2.0));
            i.group = group;
        }
        items
    };
    let outside = DisplayList { items: strokes(None), ..Default::default() };
    assert_eq!(joined_runs(&outside), [0, 0]);
    let inside = DisplayList { items: strokes(Some(0)), groups: faded_half(), ..Default::default() };
    let runs = joined_runs(&inside);
    assert!(runs[0] != 0 && runs[0] == runs[1], "{runs:?}");
    // A stroke piece never joins a fill piece beside it, faded or not: the group composites it over.
    let mut mixed = halves(true, RED, BLUE);
    for i in &mut mixed {
        i.group = Some(0);
    }
    mixed[1].fill = None;
    mixed[1].stroke = Some(anicraft_doc::Stroke::new(BLUE, 2.0));
    let mixed = DisplayList { items: mixed, groups: faded_half(), ..Default::default() };
    assert_eq!(joined_runs(&mixed), [0, 0]);
}

/// The most green shows beyond what the fills alone give, well inside the square. Over white a
/// half-alpha red fill is `(1, 0.5, 0.5)` and blue is `(0, 0, 1)`, so its green is half its red
/// and anything above that is the background coming through. (`leak` would count the
/// translucent interior's own green, which is not a seam.)
fn excess_leak(pm: &Pixmap) -> f32 {
    let mut worst = 0.0f32;
    for y in 22..78 {
        for x in 22..78 {
            let p = pm.pixel(x, y).unwrap();
            worst = worst.max(p[1] - 0.5 * p[0]);
        }
    }
    worst
}

#[test]
fn joined_fills_at_different_fades_keep_their_shared_edge() {
    // A half-transparent fill beside an opaque one: the shared edge is covered by both
    // together, so the background does not leak through it beyond the translucent fill.
    let pm = draw(halves(true, Rgba::new(1.0, 0.0, 0.0, 0.5), BLUE), askew(), Some(Rgba::WHITE));
    assert!(excess_leak(&pm) < 0.02, "{}", excess_leak(&pm));
}

#[test]
fn a_repeated_raw_piece_over_a_seam_does_not_double_paint() {
    // The half-transparent left piece drawn twice over the same area, in one run with its
    // neighbour: the overlap is added up once, so the picture matches the single draw.
    let single = halves(true, Rgba::new(1.0, 0.0, 0.0, 0.5), BLUE);
    let mut repeated = single.clone();
    repeated.push(DisplayItem { joins: true, ..single[0].clone() });
    let one = draw(single, askew(), Some(Rgba::WHITE));
    let two = draw(repeated, askew(), Some(Rgba::WHITE));
    for y in 22..78 {
        for x in 22..78 {
            let (a, b) = (one.pixel(x, y).unwrap(), two.pixel(x, y).unwrap());
            for c in 0..4 {
                assert!((a[c] - b[c]).abs() < 0.02, "({x}, {y}) channel {c}: single {a:?}, repeated {b:?}");
            }
        }
    }
}

/// Adds the square `x, y, w, h` to `p`, wound the other way round when `reversed`.
fn push_square(p: &mut Path, x: f32, y: f32, w: f32, h: f32, reversed: bool) {
    let v = Vec2::new;
    let mut pts = [v(x, y), v(x + w, y), v(x + w, y + h), v(x, y + h)];
    if reversed {
        pts.reverse();
    }
    p.move_to(pts[0]);
    for &q in &pts[1..] {
        p.line_to(q);
    }
    p.close();
}

/// The largest difference between the joined drawing of `items` and the same items drawn
/// apart (no run), in `groups`: each is one paint of one colour, so the two must be the same
/// picture.
fn joined_against_apart(items: Vec<DisplayItem>, groups: Vec<anicraft_doc::Group>) -> f32 {
    let apart: Vec<DisplayItem> = items.iter().cloned().map(|i| DisplayItem { joins: false, ..i }).collect();
    let dl = DisplayList { items: items.clone(), groups: groups.clone(), ..Default::default() };
    assert!(joined_runs(&dl)[1] != 0, "the second item must join the first");
    let joined = draw_in(items, groups.clone());
    let apart = draw_in(apart, groups);
    joined.data.iter().zip(&apart.data).flat_map(|(a, b)| a.iter().zip(b).map(|(x, y)| (x - y).abs())).fold(0.0f32, f32::max)
}

/// Draws `items` in `groups` through the view `draw` uses, over white.
fn draw_in(items: Vec<DisplayItem>, groups: Vec<anicraft_doc::Group>) -> Pixmap {
    let dl = DisplayList { items, groups, ..Default::default() };
    render(&dl, &View { transform: Affine::IDENTITY, width: 100, height: 100, background: Some(Rgba::WHITE) }).unwrap().0
}

#[test]
fn two_fills_of_one_colour_wound_against_each_other_unite() {
    // An opaque fill and a fill of the same colour over it, drawn the other way round: where
    // they overlap the second must not cancel the first's winding out of the run's union.
    let mut a = Path::new();
    push_square(&mut a, 10.0, 10.0, 50.0, 50.0, true);
    let mut b = Path::new();
    push_square(&mut b, 30.0, 30.0, 50.0, 50.0, false);
    let items = vec![item(a, RED, false), item(b, RED, true)];
    assert!(joined_against_apart(items, Vec::new()) < 1e-4);
}

#[test]
fn a_mirrored_fill_unites_with_a_fill_of_its_colour() {
    // The first fill is mirrored (in x = 50), so its outline winds against the second's; the
    // same paint, the same picture as drawn apart.
    let mut a = Path::new();
    push_square(&mut a, 10.0, 10.0, 50.0, 50.0, false);
    let mirror = Affine::translate(100.0, 0.0).mul(&Affine::scale(-1.0, 1.0));
    let mirrored = DisplayItem { transform: mirror, ..item(a, RED, false) };
    let mut b = Path::new();
    push_square(&mut b, 30.0, 30.0, 50.0, 50.0, false);
    let items = vec![mirrored, item(b, RED, true)];
    assert!(joined_against_apart(items, Vec::new()) < 1e-4);
}

#[test]
fn a_hole_in_a_fill_unites_with_a_fill_across_it() {
    // A fill with a hole (the hole wound against the outline, as a hole is), and a fill of the
    // same colour crossing the hole's edge: the hole stays a hole where the second fill does
    // not reach, and the second fill shows where it does.
    let mut a = Path::new();
    push_square(&mut a, 10.0, 10.0, 50.0, 50.0, true);
    push_square(&mut a, 25.0, 25.0, 20.0, 20.0, false);
    let mut b = Path::new();
    push_square(&mut b, 20.0, 20.0, 30.0, 30.0, false);
    let items = vec![item(a, RED, false), item(b, RED, true)];
    assert!(joined_against_apart(items, Vec::new()) < 1e-4);
}

#[test]
fn stroke_outlines_wound_against_each_other_unite_in_a_faded_group() {
    // Two stroke outlines of one colour in a faded group, one wound against the other and
    // overlapping it along two edges: their overlap is united, as the group's run needs.
    let mut a = Path::new();
    push_square(&mut a, 20.0, 20.0, 50.0, 50.0, false);
    let mut b = Path::new();
    push_square(&mut b, 20.0, 30.0, 50.0, 30.0, true);
    let stroked = |p: Path| DisplayItem { fill: None, stroke: Some(anicraft_doc::Stroke::new(BLUE, 6.0)), group: Some(0), ..item(p, BLUE, true) };
    let items = vec![stroked(a), stroked(b)];
    assert!(joined_against_apart(items, faded_half()) < 0.02);
}

#[test]
fn an_opaque_stroke_over_its_own_fill_composites_over_it() {
    // A stroke straddling the edge of an opaque fill of the same shape is drawn over the fill,
    // as the golden frame and the Lottie export show. Joined, its outside half would be summed
    // side by side with the fill and read as the fill's colour instead of the stroke's.
    let edge = Path::rect(20.0, 20.0, 50.0, 50.0);
    let items = vec![
        item(edge.clone(), RED, false),
        DisplayItem { fill: None, stroke: Some(anicraft_doc::Stroke::new(BLUE, 6.0)), ..item(edge, BLUE, true) },
    ];
    let apart: Vec<DisplayItem> = items.iter().cloned().map(|i| DisplayItem { joins: false, ..i }).collect();
    let joined = draw(items, askew(), Some(Rgba::WHITE));
    let apart = draw(apart, askew(), Some(Rgba::WHITE));
    let worst = joined.data.iter().zip(&apart.data).flat_map(|(a, b)| a.iter().zip(b).map(|(x, y)| (x - y).abs())).fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "{worst}");
}

/// A closed square stroke at half opacity in one group: as one outline, or as the four side
/// pieces a merge cuts it into, whose round caps overlap at the corners.
fn stroked_square(pieces: bool) -> DisplayList {
    let v = Vec2::new;
    let corners = [v(20.0, 20.0), v(80.0, 20.0), v(80.0, 80.0), v(20.0, 80.0)];
    let stroked = |mut it: DisplayItem| {
        it.fill = None;
        it.stroke = Some(anicraft_doc::Stroke::new(BLUE, 20.0));
        it.group = Some(0);
        it
    };
    let items = if pieces {
        (0..4)
            .map(|i| {
                let mut p = Path::new();
                p.move_to(corners[i]);
                p.line_to(corners[(i + 1) % 4]);
                stroked(item(p, BLUE, i > 0))
            })
            .collect()
    } else {
        let mut p = Path::new();
        p.move_to(corners[0]);
        for c in &corners[1..] {
            p.line_to(*c);
        }
        p.close();
        vec![stroked(item(p, BLUE, false))]
    };
    let groups = vec![anicraft_doc::Group { parent: None, alpha: 0.5, blend: BlendMode::Normal, filters: Arc::from(Vec::new()), clip: None }];
    DisplayList { items, groups, ..Default::default() }
}

#[test]
fn stroke_pieces_overlapping_at_a_corner_cover_it_once_in_a_group() {
    // The pieces of one stroke overlap at its corners. In a half-opacity group the overlap
    // must count once, as the closed stroke's own round join does, not twice.
    let view = View { transform: Affine::IDENTITY, width: 100, height: 100, background: None };
    let whole = render(&stroked_square(false), &view).unwrap().0;
    let pieces = render(&stroked_square(true), &view).unwrap().0;
    assert!((whole.pixel(50, 20).unwrap()[3] - 0.5).abs() < 0.05, "the square is drawn: {:?}", whole.pixel(50, 20));
    let mut worst = 0.0f32;
    for y in 0..100 {
        for x in 0..100 {
            let (a, b) = (whole.pixel(x, y).unwrap(), pieces.pixel(x, y).unwrap());
            for c in 0..4 {
                worst = worst.max((a[c] - b[c]).abs());
            }
        }
    }
    assert!(worst < 0.02, "the pieces differ from the closed stroke by {worst}");
}

#[test]
fn a_piece_is_looked_for_only_where_its_bounds_reach() {
    // Ten thousand small pieces in a grid, none touching another: a query finds the few pieces
    // beside it, not every piece before it, so uniting a run of pieces is not quadratic in the
    // run. A piece across a cell's edge is found from either side.
    let at = |x0: i32, y0: i32, x1: i32, y1: i32| IRect { x0, y0, x1, y1 };
    let mut near = BoundsIndex::default();
    for i in 0..10_000usize {
        let (x, y) = ((i % 100) as i32 * 20, (i / 100) as i32 * 20);
        near.insert(i, at(x, y, x + 10, y + 10));
    }
    let found = near.candidates(at(500, 500, 510, 510));
    assert!(found.len() <= 4, "{found:?}");
    near.insert(10_000, at(120, 0, 140, 10));
    assert!(near.candidates(at(126, 0, 130, 1)).contains(&10_000));
    assert!(near.candidates(at(138, 0, 139, 1)).contains(&10_000));
    assert!(!near.candidates(at(300, 300, 301, 301)).contains(&10_000));
}

/// A closed outline through `pts`.
fn outline(pts: &[(f32, f32)]) -> Path {
    let mut p = Path::new();
    p.move_to(Vec2::new(pts[0].0, pts[0].1));
    for &(x, y) in &pts[1..] {
        p.line_to(Vec2::new(x, y));
    }
    p.close();
    p
}

#[test]
fn a_repeated_raw_piece_partly_over_its_copy_paints_the_overlap_once() {
    // The half-transparent piece drawn again, moved so the two only partly overlap, in one run:
    // where they overlap the colour counts once, as one drawing of their union does.
    let half = Rgba::new(1.0, 0.0, 0.0, 0.5);
    let items = vec![item(Path::rect(10.0, 10.0, 40.0, 40.0), half, false), item(Path::rect(30.0, 30.0, 40.0, 40.0), half, true)];
    let union = outline(&[(10.0, 10.0), (50.0, 10.0), (50.0, 30.0), (70.0, 30.0), (70.0, 70.0), (30.0, 70.0), (30.0, 50.0), (10.0, 50.0)]);
    let joined = draw(items, Affine::IDENTITY, Some(Rgba::WHITE));
    let one = draw(vec![item(union, half, false)], Affine::IDENTITY, Some(Rgba::WHITE));
    let worst = joined.data.iter().zip(&one.data).flat_map(|(a, b)| a.iter().zip(b).map(|(x, y)| (x - y).abs())).fold(0.0f32, f32::max);
    assert!(worst < 0.02, "{worst}");
}

#[test]
fn a_repeat_in_another_alpha_is_drawn_over_not_united_with_its_copy() {
    // A piece drawn again, joined to it, at full opacity: the two are different paints, so the
    // second is drawn over the first and the middle shows the full colour, not the half.
    let sq = Path::rect(20.0, 20.0, 50.0, 50.0);
    let items = vec![item(sq.clone(), Rgba::new(1.0, 0.0, 0.0, 0.5), false), item(sq, RED, true)];
    let pm = draw(items, Affine::IDENTITY, Some(Rgba::WHITE));
    let p = pm.pixel(45, 45).unwrap();
    assert!((p[0] - 1.0).abs() < 0.01 && p[1] < 0.01 && p[2] < 0.01, "{p:?}");
}

#[test]
fn two_pieces_with_one_bounding_box_are_both_drawn() {
    // Two triangles of one colour that make up one square (cut on its diagonal) have the same
    // bounds and paint but are different pieces: neither may be dropped as a repeat of the other.
    let upper = outline(&[(20.0, 20.0), (70.0, 20.0), (70.0, 70.0)]);
    let lower = outline(&[(20.0, 20.0), (70.0, 70.0), (20.0, 70.0)]);
    let items = vec![item(upper, RED, false), item(lower, RED, true)];
    // Against the square itself: drawn apart, the two leave an anti-aliased seam along the cut.
    let joined = draw(items, Affine::IDENTITY, Some(Rgba::WHITE));
    let square = draw(vec![item(Path::rect(20.0, 20.0, 50.0, 50.0), RED, false)], Affine::IDENTITY, Some(Rgba::WHITE));
    let worst = joined.data.iter().zip(&square.data).flat_map(|(a, b)| a.iter().zip(b).map(|(x, y)| (x - y).abs())).fold(0.0f32, f32::max);
    assert!(worst < 1e-3, "{worst}");
}

#[test]
fn pieces_in_the_hole_of_a_united_run_are_not_checked_against_all_of_it() {
    // A ring of four bars of one colour, overlapping at its corners, is one united piece whose
    // bounds cover its hole. Small squares of another colour in the hole touch none of the bars,
    // so checking them against the ring costs nothing more than leaving them out: the count does
    // not grow with them.
    let checks = |squares: usize| {
        let mut items = vec![item(Path::rect(10.0, 10.0, 80.0, 20.0), RED, false), item(Path::rect(10.0, 70.0, 80.0, 20.0), RED, true), item(Path::rect(10.0, 10.0, 20.0, 80.0), RED, true), item(Path::rect(70.0, 10.0, 20.0, 80.0), RED, true)];
        for i in 0..squares {
            let (x, y) = (32.0 + (i % 8) as f32 * 4.0, 32.0 + (i / 8) as f32 * 4.0);
            items.push(item(Path::rect(x, y, 2.0, 2.0), BLUE, true));
        }
        OVERLAP_CHECKS.with(|c| c.set(0));
        let _ = draw(items, Affine::IDENTITY, Some(Rgba::WHITE));
        OVERLAP_CHECKS.with(|c| c.get())
    };
    let ring = checks(0);
    let with_squares = checks(64);
    assert!(with_squares <= ring, "the squares in the hole cost {} checks", with_squares - ring);
}
