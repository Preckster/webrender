/* Copyright (c) Preck.Dev
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! A gradient along an axis is cut into one rectangle for each pair of stops.
//! Each of them has to begin exactly where the one before it ends (Mozilla's
//! bug 2072750): the edges are rounded to device pixels afterwards, so that the
//! smallest difference on half a pixel leaves a gap one pixel wide.

use api::{ColorF, GradientStop};
use api::units::*;
use crate::prim_store::gradient::decompose_axis_aligned_gradient;

const LENGTH: f32 = 100.0;

/// The places of the two inner stops, in pixels.
const STOPS: [(f32, f32); 6] = [
    (0.2, 26.5),
    (0.7, 29.5),
    (0.2, 3.6),
    (0.2, 16.4),
    (0.2, 59.0),
    (0.7, 59.0),
];

/// The start and the end of each rectangle along the axis of the gradient, from
/// the left or the top.
fn pieces(origin: f32, places: (f32, f32), vertical: bool, reversed: bool) -> Vec<(f32, f32)> {
    let rect = LayoutRect::from_origin_and_size(
        LayoutPoint::new(origin, origin),
        LayoutSize::new(LENGTH, LENGTH),
    );
    let far = if vertical {
        LayoutPoint::new(0.0, LENGTH)
    } else {
        LayoutPoint::new(LENGTH, 0.0)
    };
    let (start, end) = if reversed {
        (far, LayoutPoint::zero())
    } else {
        (LayoutPoint::zero(), far)
    };
    let stops: Vec<_> = [0.0, places.0 / LENGTH, places.1 / LENGTH, 1.0]
        .iter()
        .map(|&offset| GradientStop { offset, color: ColorF::BLACK })
        .collect();

    let mut pieces = Vec::new();
    decompose_axis_aligned_gradient(
        &rect,
        rect.size(),
        start,
        end,
        &stops,
        &rect,
        |piece, _, _, _, _| {
            pieces.push(if vertical {
                (piece.min.y, piece.max.y)
            } else {
                (piece.min.x, piece.max.x)
            });
        },
    );
    pieces
}

fn check(vertical: bool, reversed: bool) {
    for &origin in &[0.0, 8.0, 100.0, 1000.0] {
        for &places in &STOPS {
            let pieces = pieces(origin, places, vertical, reversed);
            assert_eq!(pieces.len(), 3, "{:?} at {}", places, origin);
            assert_eq!(pieces[0].0, origin);
            assert_eq!(pieces[2].1, origin + LENGTH);
            for pair in pieces.windows(2) {
                assert_eq!(pair[0].1, pair[1].0, "{:?} at {}", places, origin);
            }
        }
    }
}

#[test]
fn pieces_to_the_right_have_no_gap() {
    check(false, false);
}

#[test]
fn pieces_to_the_left_have_no_gap() {
    check(false, true);
}

#[test]
fn pieces_to_the_bottom_have_no_gap() {
    check(true, false);
}

#[test]
fn pieces_to_the_top_have_no_gap() {
    check(true, true);
}
