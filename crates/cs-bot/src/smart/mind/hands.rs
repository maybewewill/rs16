//! Hands and feet, every command: aiming, shooting, doors, the bomb.

use super::*;

impl Mind {
    pub(super) fn act_with_hands(
        &mut self,
        me: &Me,
        a: &Around<'_>,
        step: &Step,
        act: &mut Act,
        dt: f32,
    ) {
        let now = a.round.now;
        // A hatch over the ladder, or one in the floor above it.
        let hatch = a.block.is_some_and(|b| !b.door) && self.legs.climbs();
        if hatch && self.target.is_none() && self.open(me, a, act, dt) {
            return;
        }
        if let Some((yaw, pitch)) = step.look.filter(|_| self.target.is_none() || step.ladder) {
            self.hand.turn(
                (yaw, pitch),
                (0.0, 0.0),
                Grip::Alert,
                a.skill.aim,
                &mut self.dice,
                dt,
            );
            act.weapon = Some(self.best_weapon(me, 600.0));
            // No hand is free for a grenade on a ladder.
            self.throwing = None;
            return;
        }
        if self.throw_on(me, a, act, dt) {
            return;
        }
        if self.planting(me, a, act) || self.defusing(me, a, act, dt) {
            return;
        }
        if let Some(i) = self.eyes.iter().position(|e| Some(e.id) == self.target) {
            return self.shoot(me, i, a, act, dt);
        }
        if self.open(me, a, act, dt) {
            return;
        }
        // The last shots after somebody who is gone.
        if now < self.spray && self.pulled && gun(me.weapon()).auto {
            act.fire = true;
        } else {
            self.pulled = false;
        }
        if self.press(me, a, act, dt) {
            return;
        }
        self.look_on(me, a, act, dt);
        self.touch_hostage(me, a, act);
    }

    /// The view, the weapon and loading while nobody is in sight.
    pub(super) fn look_on(&mut self, me: &Me, a: &Around<'_>, act: &mut Act, dt: f32) {
        let now = a.round.now;
        if let Some((flash, until)) = self.away {
            if now >= until {
                self.away = None;
            } else if a.world.trace_line(me.eye, flash).fraction >= 1.0 {
                let (yaw, _) = towards(me, flash);
                self.hand.turn(
                    (yaw + 150.0, 5.0),
                    (0.0, 0.0),
                    Grip::Alert,
                    a.skill.aim,
                    &mut self.dice,
                    dt,
                );
                act.weapon = Some(self.best_weapon(me, 600.0));
                return;
            }
        }
        let look = self.wide.or(self.look);
        let goal = look.map_or((self.hand.yaw, 0.0), |p| towards(me, p));
        // Never at the floor or the sky for long.
        let pitch = goal.1.clamp(-38.0, 38.0);
        let grip = if self.hurry { Grip::Alert } else { self.grip };
        self.hand.turn(
            (goal.0, pitch),
            (0.0, 0.0),
            grip,
            a.skill.aim,
            &mut self.dice,
            dt,
        );
        let far = self.look.map_or(900.0, |p| p.distance(me.eye)).max(400.0);
        let weapon = self.best_weapon(me, far);
        let calm = now - self.alarm;
        let long = self.goal.is_some() && !self.quiet && self.way.len() > 6;
        // With the knife one runs faster, as long as nobody can be near.
        let early = a.round.age < 12.0 && calm > 20.0 && a.round.planted.is_none();
        act.weapon = Some(
            if early && long && a.skill.tactics > 0.2 && weapon.is_primary() {
                W::Knife
            } else {
                weapon
            },
        );
        act.reload =
            me.ready && !me.reloading && me.weapon() == weapon && load(&me.inv, weapon, calm);
        // Out of the scope to walk, into it to watch.
        if weapon == me.weapon() && weapon.is_sniper() && me.ready {
            let zoomed = me.fov < 85.0;
            let watch = self.goal.is_none() && far > 900.0 && calm > 1.0;
            act.fire2 = zoomed != watch && self.dice.chance(0.3);
        }
    }

    /// Opens a door that is in the way, or breaks what can be broken.
    pub(super) fn open(&mut self, me: &Me, a: &Around<'_>, act: &mut Act, dt: f32) -> bool {
        let now = a.round.now;
        let Some(block) = a
            .block
            .filter(|b| self.goal.is_some() && !self.stand && b.far < 90.0)
        else {
            return false;
        };
        let known = |at: Vec3| at.distance(block.at) < 70.0;
        if self.tough.is_some_and(|t| known(t.0) && now < t.1) {
            return false;
        }
        if !known(self.hit.0) || !(0.0..1.0).contains(&(now - self.hit.2)) {
            self.hit = (block.at, now, now);
        }
        self.hit.2 = now;
        if now - self.hit.1 > if block.door { 5.0 } else { 3.5 } {
            // It is still there: another way, if there is one.
            self.tough = Some((block.at, now + 12.0));
            self.bar(a, block.at);
            self.legs.give_up(now);
            return false;
        }
        let (yaw, pitch) = towards(me, block.at);
        self.hand.turn(
            (yaw, pitch),
            (0.0, 0.0),
            Grip::Alert,
            a.skill.aim,
            &mut self.dice,
            dt,
        );
        let off = angle_diff(self.hand.yaw, yaw).hypot(self.hand.pitch - pitch);
        let weapon = self.best_weapon(me, 600.0);
        act.weapon = Some(if block.door { me.weapon() } else { weapon });
        if block.door {
            if off < 35.0 && block.far < 52.0 && now - self.used > 1.2 {
                self.used = now;
                act.hold_use = true;
            }
            return true;
        }
        let near = if weapon == W::Knife { 30.0 } else { 60.0 };
        if block.far < near {
            (act.go, act.jump) = (Vec2::ZERO, false);
            self.legs.rest_here(me, now);
        }
        if off < 14.0
            && me.weapon() == weapon
            && me.ready
            && (weapon != W::Knife || block.far < 40.0)
        {
            // One click at a time, whatever the weapon is.
            act.fire = !self.pulled;
            self.pulled = act.fire;
        } else {
            self.pulled = false;
        }
        true
    }

    pub(super) fn best_weapon(&self, me: &Me, far: f32) -> W {
        draw(&me.inv, far, |_| true)
    }

    pub(super) fn planting(&mut self, me: &Me, a: &Around<'_>, act: &mut Act) -> bool {
        let Job::Plant { .. } = self.job else {
            return false;
        };
        if !me.bomb || !me.in_site || !me.ground || self.goal.is_some() || self.target.is_some() {
            return false;
        }
        act.weapon = Some(W::C4);
        act.go = Vec2::ZERO;
        act.jump = false;
        act.duck = me.ducked || a.skill.tactics > 0.5;
        act.fire = me.weapon() == W::C4;
        true
    }

    pub(super) fn defusing(&mut self, me: &Me, a: &Around<'_>, act: &mut Act, dt: f32) -> bool {
        let (Job::Defuse, Some(bomb)) = (self.job, a.round.planted) else {
            return false;
        };
        let Some(at) = bomb.pos else { return false };
        if !near_bomb(me, at) || me.blind() && bomb.defuser != Some(self.id) {
            return false;
        }
        let now = a.round.now;
        let need = if me.kit { 5.0 } else { 10.0 };
        let at_it = bomb.defuser == Some(self.id);
        if self.target.is_some() {
            // Nearly done, or no time to fight: go on.
            let left = bomb.done.filter(|_| at_it).map_or(need, |d| d - now);
            let forced = bomb.blows - now < need + 1.5;
            if left > 1.6 && !forced {
                return false;
            }
        }
        let (yaw, pitch) = towards(me, at);
        self.hand.turn(
            (yaw, pitch),
            (0.0, 0.0),
            Grip::Alert,
            a.skill.aim,
            &mut self.dice,
            dt,
        );
        let off = angle_diff(self.hand.yaw, yaw).hypot(self.hand.pitch - pitch);
        act.hold_use = off < 22.0;
        act.go = Vec2::ZERO;
        act.jump = false;
        act.duck = true;
        true
    }

    /// The use key on a button right here.
    pub(super) fn press(&mut self, me: &Me, a: &Around<'_>, act: &mut Act, dt: f32) -> bool {
        let now = a.round.now;
        let Some((at, _)) = self.button.filter(|b| now < b.1 && self.goal.is_none()) else {
            return false;
        };
        if at.distance(me.eye) > 90.0 {
            return false;
        }
        let to = towards(me, at);
        let skill = a.skill.aim;
        self.hand
            .turn(to, (0.0, 0.0), Grip::Alert, skill, &mut self.dice, dt);
        let off = angle_diff(self.hand.yaw, to.0).hypot(self.hand.pitch - to.1);
        // Right up to it: some want to be touched.
        let flat = (at - me.pos).truncate();
        act.go = if flat.length() > 17.0 {
            flat.normalize_or_zero() * 0.7
        } else {
            Vec2::ZERO
        };
        if !(0.0..3.0).contains(&(now - self.at_button)) {
            self.at_button = now;
        }
        let there = flat.length() < 24.0 || now - self.at_button > 0.8;
        if off < 12.0 && there && now - self.used > 0.6 {
            self.used = now;
            act.hold_use = true;
            // Pressed: what was closed may be open now.
            self.button = Some((at, now));
            self.nope.clear();
            self.legs.forgive();
        }
        true
    }

    pub(super) fn shoot(&mut self, me: &Me, i: usize, a: &Around<'_>, act: &mut Act, dt: f32) {
        let now = a.round.now;
        let skill = a.skill;
        let eye = &self.eyes[i];
        let g = eye.glimpse;
        let weapon = self.best_weapon(me, g.far);
        act.weapon = Some(weapon);
        let gun = gun(weapon);
        // The eyes are behind, and the head guesses where it is by now.
        let lag = lerp(0.17, 0.07, skill.aim);
        let (spot, vel) = eye.seen_at(now - lag);
        let up = match (self.head && g.head, g.chest) {
            (true, true) => {
                Vec3::Z
                    * if a.others.iter().any(|o| o.id == eye.id && o.ducked) {
                        12.0
                    } else {
                        10.0
                    }
            }
            _ => Vec3::ZERO,
        };
        let guess = spot + up + vel * lag * lerp(0.3, 0.95, skill.aim);
        let (yaw, pitch) = towards(me, guess);
        // Bullets go where the kick points: pull against it.
        let hold = lerp(0.05, 0.95, skill.aim);
        let goal = (
            yaw - me.punch.y * hold,
            (pitch - me.punch.x * hold).clamp(-85.0, 85.0),
        );
        let around = (guess - me.eye).truncate().perp().normalize_or_zero();
        let slide = (vel - me.vel).truncate().dot(around);
        let follow = (slide / g.far.max(60.0)).to_degrees();
        self.hand.turn(
            goal,
            (follow * lerp(0.4, 0.95, skill.aim), 0.0),
            Grip::Aim,
            skill.aim,
            &mut self.dice,
            dt,
        );

        let shot = (self.hand.yaw + me.punch.y, self.hand.pitch + me.punch.x);
        let off = angle_diff(shot.0, yaw).hypot(shot.1 - pitch);
        let size = if self.head && g.head { 6.5 } else { 11.0 };
        let fit = (size / g.far.max(40.0)).atan().to_degrees() * lerp(1.05, 2.8, clumsy(skill.aim))
            + 0.25;
        let speed = me.vel.truncate().length();
        let out = me.weapon() == weapon;
        // Nobody begins to shoot at an enemy who is gone; a burst that runs ends a moment late.
        let gone = now - eye.last;
        let seen = gone < 0.02 || (gun.auto && self.pulled && gone < self.late);
        let ready = now >= eye.ready;
        if gone < 0.02 && mate_in_line(me, guess, a.mates) {
            since(&mut self.masked, now);
        }
        let close = g.far < 260.0;

        self.dance_or_stand(me, i, gun.still, a, act);

        // Through the scope.
        if out && weapon.is_sniper() && me.ready {
            let zoomed = me.fov < 85.0;
            if !zoomed && g.far > 260.0 {
                act.fire2 = true;
                return;
            }
        }
        if weapon == W::Knife {
            act.fire2 = out && g.far < 62.0;
            act.fire = out && g.far < 72.0 && !act.fire2;
            return;
        }
        if out && clip(&me.inv, weapon).0 == 0 {
            act.reload = me.ready;
            self.pulled = false;
            return;
        }
        // Counting the shots of this burst.
        let now_in = clip(&me.inv, weapon).0;
        if now_in < self.clip {
            let fired = (self.clip - now_in).min(255) as u8;
            self.shots = self.shots.saturating_sub(fired);
            if self.shots == 0 {
                self.new_burst(me, g.far, a);
                self.pulled = false;
            }
        }
        self.clip = now_in;
        if !out || !seen || !ready || now < self.pause {
            self.pulled &= now >= self.pause;
            return;
        }
        let steady = speed <= gun.still
            || close
            || (gun.still < 100.0 && g.far < 420.0 && !weapon.is_sniper());
        // Once a burst runs the hand may be a little off.
        let fit = if self.pulled && gun.auto {
            fit * 2.0 + 0.5
        } else {
            fit
        };
        if off < fit && steady && !mate_in_line(me, guess, a.mates) {
            act.fire = gun.auto || !self.pulled;
            self.pulled = act.fire;
        } else {
            self.pulled = false;
        }
    }

    /// The feet in a fight: still for the shot, aside between shots and when it is close.
    pub(super) fn dance_or_stand(
        &mut self,
        me: &Me,
        i: usize,
        still: f32,
        a: &Around<'_>,
        act: &mut Act,
    ) {
        if !self.stand || !me.ground {
            // On the way into cover the feet go on.
            return;
        }
        let now = a.round.now;
        let eye = &self.eyes[i];
        let far = eye.glimpse.far;
        let to = (eye.trail[0].1 - me.pos).truncate().normalize_or_zero();
        let skilled = a.skill.aim > 0.25;
        let waits = now + 0.1 < self.pause || now + 0.12 < eye.ready;
        let moving = skilled
            && !me.weapon().is_sniper()
            && now >= self.duck_until
            && (still > 200.0 && far < 700.0 || waits || far < 230.0);
        if !moving {
            act.go = brake(me, still.min(60.0));
            return;
        }
        if now >= self.dance.1 {
            self.dance = (-self.dance.0, now + self.dice.between(0.22, 0.6));
        }
        let mut dir = to.perp() * self.dance.0;
        // Shotguns want to be near.
        if gun(me.weapon()).reach < 900.0 && far > 260.0 {
            dir = (dir * 0.5 + to).normalize_or_zero();
        }
        if !floor_there(me, dir, a) {
            self.dance = (-self.dance.0, now + 0.3);
            act.go = brake(me, 30.0);
            return;
        }
        act.go = dir;
    }
}

/// Whether one can take a step to the side without a wall or a fall.
fn floor_there(me: &Me, dir: Vec2, a: &Around<'_>) -> bool {
    let to = me.pos + (dir * 44.0).extend(0.0);
    a.world.trace_line(me.pos, to).fraction >= 1.0
        && a.world.trace_line(to, to - Vec3::Z * 90.0).fraction < 1.0
}
