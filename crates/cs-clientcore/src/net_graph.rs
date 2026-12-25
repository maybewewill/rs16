//! What the engine keeps for `net_graph` (hw.dll): the last updates (`cl.frames`), the last commands
//! (`cl.commands`) and the flow in both directions (`Netchan_UpdateFlow`).

use cs_proto48::messages::UpdateLoad;

/// So many updates and commands are remembered.
pub const UPDATE_BACKUP: u32 = 64;

/// One update of the server, under its number in the channel.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UpdateSample {
    /// It brought no entities, or some that could not be used.
    pub refused: bool,
    /// It never came.
    pub lost: bool,
    /// The server had held updates back before it.
    pub choked: bool,
    /// Seconds from the command it answers to its arrival.
    pub latency: f64,
    pub load: UpdateLoad,
    /// The whole packet.
    pub bytes: u16,
}

/// One command, under its number in the channel.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CommandSample {
    pub sent_at: f64,
    /// How far the picture had gone from one update to the next: over 1 it guessed.
    pub lerp: f32,
    /// It waited for a later packet.
    pub held: bool,
    /// `clc_move` and `clc_delta`, 0 when it was held.
    pub bytes: u32,
}

/// `flow_t` of one direction.
#[derive(Debug, Clone, Default)]
struct Flow {
    /// When a packet passed and how large it was.
    packets: [(f64, u32); 32],
    next: usize,
    counted_at: f64,
    average: f32,
}

impl Flow {
    /// The size of a packet's IP and UDP headers.
    const HEADERS: usize = 28;

    fn add(&mut self, bytes: usize, now: f64) {
        self.packets[self.next % 32] = (now, (bytes + Self::HEADERS) as u32);
        self.next = self.next.wrapping_add(1);
    }

    /// Kilobytes a second over fifteen packets, eased (hw.dll `0x101dd3f0`).
    fn count(&mut self, now: f64) {
        if now - self.counted_at < 0.1 {
            return;
        }
        self.counted_at = now + 0.1;
        let packet = |back: usize| self.packets[self.next.wrapping_sub(back) % 32];
        let bytes: u32 = (2..17).map(|back| packet(back).1).sum();
        let seconds: f64 = (2..17)
            .map(|back| packet(back - 1).0 - packet(back).0)
            .sum();
        let rate = if seconds == 0.0 {
            0.0
        } else {
            (f64::from(bytes) / seconds) as f32 / 1024.0
        };
        self.average = (f64::from(self.average) * (2.0 / 3.0) + f64::from(rate) / 3.0) as f32;
    }
}

/// The numbers behind `net_graph`, kept by the connection.
#[derive(Debug, Clone)]
pub struct NetGraphTelemetry {
    updates: [UpdateSample; UPDATE_BACKUP as usize],
    commands: [CommandSample; UPDATE_BACKUP as usize],
    incoming: u32,
    outgoing: u32,
    /// The last update that described the player.
    described: u32,
    flow_in: Flow,
    flow_out: Flow,
}

impl Default for NetGraphTelemetry {
    fn default() -> Self {
        Self {
            updates: [UpdateSample::default(); UPDATE_BACKUP as usize],
            commands: [CommandSample::default(); UPDATE_BACKUP as usize],
            incoming: 0,
            outgoing: 0,
            described: 0,
            flow_in: Flow::default(),
            flow_out: Flow::default(),
        }
    }
}

impl NetGraphTelemetry {
    /// The number of the newest update.
    pub fn incoming(&self) -> u32 {
        self.incoming
    }

    /// The number the next command gets.
    pub fn outgoing(&self) -> u32 {
        self.outgoing
    }

    /// The update of that number, or the one 64 before it.
    pub fn update(&self, sequence: u32) -> &UpdateSample {
        &self.updates[(sequence % UPDATE_BACKUP) as usize]
    }

    /// The command of that number, or the one 64 before it.
    pub fn command(&self, sequence: u32) -> &CommandSample {
        &self.commands[(sequence % UPDATE_BACKUP) as usize]
    }

    fn update_mut(&mut self, sequence: u32) -> &mut UpdateSample {
        &mut self.updates[(sequence % UPDATE_BACKUP) as usize]
    }

    /// Kilobytes a second from the server.
    pub fn in_rate(&self) -> f32 {
        self.flow_in.average
    }

    /// Kilobytes a second to the server.
    pub fn out_rate(&self) -> f32 {
        self.flow_out.average
    }

    /// Milliseconds the server took to answer, over the last eight updates.
    pub fn ping_ms(&self) -> f32 {
        let answered = (0..8)
            .map(|back| self.update(self.incoming.wrapping_sub(back)))
            .filter(|u| !u.refused && !u.lost);
        let (count, sum) = answered.fold((0, 0.0), |(n, sum), u| (n + 1, sum + u.latency));
        if count == 0 {
            0.0
        } else {
            (sum * 1000.0 / f64::from(count)) as f32
        }
    }

    /// The percentage lost of the last 64 updates (`clc_move` tells the server; hw.dll
    /// `0x101a3a40`), cut to a whole number.
    pub fn recent_loss(&self) -> u8 {
        let lost = self.updates.iter().filter(|u| u.lost).count();
        (lost * 100 / UPDATE_BACKUP as usize) as u8
    }

    /// A packet of the server came.
    pub fn packet_in(&mut self, bytes: usize, now: f64) {
        self.flow_in.add(bytes, now);
        self.count_flows(now);
    }

    /// A packet went to the server.
    pub fn packet_out(&mut self, bytes: usize, now: f64) {
        self.flow_out.add(bytes, now);
        self.count_flows(now);
    }

    fn count_flows(&mut self, now: f64) {
        self.flow_out.count(now);
        self.flow_in.count(now);
    }

    /// The messages of update `sequence` are about to be read (`CL_ParseServerMessage`, hw.dll
    /// `0x101a7cb0`). In a game it counts as refused until its entities were taken.
    pub fn begin_update(&mut self, sequence: u32, in_game: bool) {
        self.incoming = sequence;
        let update = self.update_mut(sequence);
        if in_game {
            update.refused = true;
            update.choked = false;
        } else {
            *update = UpdateSample::default();
        }
    }

    /// `svc_clientdata` (hw.dll `0x1019eb50`): the updates since the last one are lost.
    pub fn client_data(&mut self, acknowledged: u32, now: f64) {
        let first = self.described.wrapping_add(1);
        if self.incoming > first {
            for missed in first.max(self.incoming.saturating_sub(UPDATE_BACKUP))..self.incoming {
                let update = self.update_mut(missed);
                if !update.lost {
                    update.lost = true;
                    update.latency = 0.0;
                }
            }
        }
        self.described = self.incoming;
        let latency = now - self.command(acknowledged).sent_at;
        let update = self.update_mut(self.incoming);
        update.lost = false;
        update.latency = latency;
        update.load = UpdateLoad::default();
        update.bytes = 0;
    }

    /// The entities of the newest update were taken, or not.
    pub fn entities(&mut self, taken: bool) {
        self.update_mut(self.incoming).refused = !taken;
    }

    /// `svc_choke`.
    pub fn mark_choked(&mut self) {
        self.update_mut(self.incoming).choked = true;
    }

    /// The messages were read; `bytes` of the packet count in a game only.
    pub fn end_update(&mut self, load: &UpdateLoad, bytes: usize, in_game: bool) {
        let update = self.update_mut(self.incoming);
        update.load.add(load);
        if in_game {
            update.bytes = update.bytes.wrapping_add(bytes as u16);
        }
    }

    /// Command `sequence` went out with `bytes`, or was held back (`CL_Move`, hw.dll `0x101a3a40`).
    pub fn command_made(&mut self, sequence: u32, now: f64, sent: Option<usize>) {
        self.outgoing = sequence.wrapping_add(1);
        let command = &mut self.commands[(sequence % UPDATE_BACKUP) as usize];
        command.sent_at = now;
        command.held = sent.is_none();
        command.bytes = sent.unwrap_or(0) as u32;
    }

    /// How far the picture after the newest command is between two updates (hw.dll `0x1019d660`).
    pub fn picture(&mut self, lerp: f32) {
        let newest = self.outgoing.wrapping_sub(1);
        self.commands[(newest % UPDATE_BACKUP) as usize].lerp = lerp;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_is_refused_until_its_entities_came_and_a_gap_is_lost() {
        let mut net = NetGraphTelemetry::default();
        net.command_made(10, 1.0, Some(30));
        net.begin_update(1, true);
        net.client_data(10, 1.045);
        assert!(net.update(1).refused);
        net.entities(true);
        let load = UpdateLoad {
            client: 20,
            ..UpdateLoad::default()
        };
        net.end_update(&load, 70, true);
        let first = *net.update(1);
        assert!(!first.refused && !first.lost && !first.choked);
        assert!((first.latency - 0.045).abs() < 1e-9);
        assert_eq!((first.load.client, first.bytes), (20, 70));
        // Over eight updates, of which seven are still empty.
        assert!((net.ping_ms() - 45.0 / 8.0).abs() < 1e-3);

        net.begin_update(4, true);
        net.mark_choked();
        net.client_data(10, 1.1);
        net.entities(true);
        assert_eq!(
            [1, 2, 3, 4].map(|n| net.update(n).lost),
            [false, true, true, false]
        );
        assert!(net.update(4).choked);
        assert_eq!(net.recent_loss(), 3, "2 of 64");

        // Nothing of the player and no entities in it: refused, and lost for the next one.
        net.begin_update(5, true);
        net.end_update(&load, 30, true);
        assert!(net.update(5).refused && !net.update(5).lost);
        net.begin_update(6, true);
        net.client_data(10, 1.2);
        assert!(net.update(5).lost);
        net.entities(false);
        assert!(net.update(6).refused);
    }

    /// Every update of the sign-on counts as lost with the first one of the game.
    #[test]
    fn the_first_client_data_loses_what_came_before_it() {
        let mut net = NetGraphTelemetry::default();
        for sequence in 1..=100 {
            net.begin_update(sequence, false);
            net.end_update(&UpdateLoad::default(), 500, false);
        }
        assert_eq!((net.recent_loss(), net.update(100).bytes), (0, 0));
        net.begin_update(101, true);
        net.client_data(1, 2.0);
        assert_eq!(net.recent_loss(), 98, "63 of 64");
    }

    #[test]
    fn a_held_command_has_no_size_and_the_newest_gets_the_lerp() {
        let mut net = NetGraphTelemetry::default();
        net.command_made(7, 1.0, Some(44));
        net.picture(0.5);
        net.command_made(8, 1.01, None);
        net.picture(1.5);
        assert_eq!(net.outgoing(), 9);
        let of = |n| {
            let c = net.command(n);
            (c.held, c.bytes, c.lerp)
        };
        assert_eq!((of(7), of(8)), ((false, 44, 0.5), (true, 0, 1.5)));
    }

    /// 100 bytes and the 28 of the headers every hundredth of a second are 12.5 kilobytes a second.
    #[test]
    fn the_flow_is_eased_and_counted_five_times_a_second() {
        let mut net = NetGraphTelemetry::default();
        let mut seen = Vec::new();
        for i in 1..=400 {
            net.packet_out(100, 10.0 + f64::from(i) * 0.01);
            if seen.last() != Some(&net.out_rate()) {
                seen.push(net.out_rate());
            }
        }
        assert!((18..=22).contains(&seen.len()), "{}", seen.len());
        assert!((net.out_rate() - 12.5).abs() < 0.05, "{}", net.out_rate());
        assert_eq!(net.in_rate(), 0.0);
    }
}
