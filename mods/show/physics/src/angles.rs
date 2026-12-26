//! Between a turn in space and the three angles of an entity.

use glam::{Mat3, Quat, Vec3};

/// The turn of an entity with these angles: around z by the yaw, then the nose up by the pitch, then
/// the roll. Models have the pitch the other way round than players.
pub fn turn_of(angles: Vec3) -> Quat {
    let [pitch, yaw, roll] = angles.to_array().map(f32::to_radians);
    Quat::from_rotation_z(yaw) * Quat::from_rotation_y(-pitch) * Quat::from_rotation_x(roll)
}

/// The angles of a turn that are nearest to the ones before. A client moves each angle for itself from
/// one update to the next, so none of them may jump.
pub fn angles_of(turn: Quat, before: Vec3) -> Vec3 {
    let m = Mat3::from_quat(turn);
    let up = m.x_axis.z.clamp(-1.0, 1.0);
    let near = |angle: f32, old: f32| angle - ((angle - old + 180.0) / 360.0).floor() * 360.0;
    let near = |a: Vec3| {
        Vec3::new(
            near(a.x, before.x),
            near(a.y, before.y),
            near(a.z, before.z),
        )
    };
    if up.abs() > 0.9995 {
        // The nose is up or down: yaw and roll do the same, so the yaw stays.
        let rest = Mat3::from_rotation_z(-before.y.to_radians()) * m;
        let pitch = rest.x_axis.z.atan2(rest.x_axis.x);
        let rest = Mat3::from_rotation_y(pitch) * rest;
        let roll = rest.y_axis.z.atan2(rest.z_axis.z);
        return near(Vec3::new(pitch.to_degrees(), before.y, roll.to_degrees()));
    }
    let yaw = m.x_axis.y.atan2(m.x_axis.x).to_degrees();
    let roll = m.y_axis.z.atan2(m.z_axis.z).to_degrees();
    let one = near(Vec3::new(up.asin().to_degrees(), yaw, roll));
    let half = Vec3::splat(180.0);
    let other = near(Vec3::new(180.0 - one.x, one.y + half.y, one.z + half.z));
    let far = |a: Vec3| (a - before).length_squared();
    if far(one) <= far(other) { one } else { other }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(a: Quat, b: Quat) -> bool {
        a.dot(b).abs() > 1.0 - 1e-5
    }

    #[test]
    fn a_nose_that_goes_up_is_a_pitch_above_zero() {
        let nose = turn_of(Vec3::new(30.0, 0.0, 0.0)) * Vec3::X;
        assert!(
            (nose - Vec3::new(0.866, 0.0, 0.5)).length() < 1e-3,
            "{nose}"
        );
        let left = turn_of(Vec3::new(0.0, 90.0, 0.0)) * Vec3::X;
        assert!((left - Vec3::Y).length() < 1e-5, "{left}");
    }

    /// A box that tumbles over all its axes: the angles are right in every step and go on smoothly,
    /// also where the nose is straight up.
    #[test]
    fn no_angle_jumps_while_a_box_tumbles() {
        for spin in [
            Vec3::new(1.0, 7.0, 2.0),
            Vec3::new(0.0, 9.0, 0.0),
            Vec3::new(6.0, 5.0, -4.0),
        ] {
            let mut turn = Quat::IDENTITY;
            let mut angles = Vec3::ZERO;
            for step in 0..2000 {
                turn = (Quat::from_scaled_axis(spin * 0.02) * turn).normalize();
                let new = angles_of(turn, angles);
                assert!(same(turn_of(new), turn), "step {step}: {new} is not {turn}");
                // Half way between two updates the box is where it should be, or near it.
                let middle = turn_of((angles + new) / 2.0);
                let right = Quat::from_scaled_axis(spin * -0.01) * turn;
                let off = middle.angle_between(right).to_degrees();
                assert!(
                    off < 12.0,
                    "step {step}: {off} degrees off, {angles} to {new}"
                );
                angles = new;
            }
        }
    }
}
