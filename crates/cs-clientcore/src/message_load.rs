//! `cl_messages` (hw.dll `0x101a6ab0`): how many server messages came and what they weighed.

use cs_proto48::messages::MessageLoad;

/// The engine's names of the `svc_*` messages (the table at hw.dll `0x1031a23c`).
const NAMES: [&str; 60] = [
    "svc_bad",
    "svc_nop",
    "svc_disconnect",
    "svc_event",
    "svc_version",
    "svc_setview",
    "svc_sound",
    "svc_time",
    "svc_print",
    "svc_stufftext",
    "svc_setangle",
    "svc_serverinfo",
    "svc_lightstyle",
    "svc_updateuserinfo",
    "svc_deltadescription",
    "svc_clientdata",
    "svc_stopsound",
    "svc_pings",
    "svc_particle",
    "svc_damage",
    "svc_spawnstatic",
    "svc_event_reliable",
    "svc_spawnbaseline",
    "svc_temp_entity",
    "svc_setpause",
    "svc_signonnum",
    "svc_centerprint",
    "svc_killedmonster",
    "svc_foundsecret",
    "svc_spawnstaticsound",
    "svc_intermission",
    "svc_finale",
    "svc_cdtrack",
    "svc_restore",
    "svc_cutscene",
    "svc_weaponanim",
    "svc_decalname",
    "svc_roomtype",
    "svc_addangle",
    "svc_newusermsg",
    "svc_packetentities",
    "svc_deltapacketentities",
    "svc_choke",
    "svc_resourcelist",
    "svc_newmovevars",
    "svc_resourcerequest",
    "svc_customization",
    "svc_crosshairangle",
    "svc_soundfade",
    "svc_filetxferfailed",
    "svc_hltv",
    "svc_director",
    "svc_voiceinit",
    "svc_voicedata",
    "svc_sendextrainfo",
    "svc_timescale",
    "svc_resourcelocation",
    "svc_sendcvarvalue",
    "svc_sendcvarvalue2",
    "svc_exec",
];

/// The console lines of `cl_messages`.
pub fn message_load_lines(load: &MessageLoad) -> Vec<String> {
    let kilobytes = |bytes: u32| f64::from(bytes as f32 / 1024.0);
    let mut out = vec!["-------- Message Load ---------".to_string()];
    let mut total = 0u32;
    for (i, (count, bytes)) in load.0.iter().enumerate().take(MessageLoad::USER) {
        if *count == 0 {
            continue;
        }
        let name = NAMES.get(i).copied().unwrap_or("bogus #");
        out.push(format!(
            "{i}:{name}: {count} msgs:{:.2}K",
            kilobytes(*bytes)
        ));
        total = total.wrapping_add(*count);
    }
    let (user, bytes) = load.0[MessageLoad::USER];
    out.push(format!("User messages:  {user}:{:.2}K", kilobytes(bytes)));
    out.push(format!(
        "------ End:  {} Total----",
        total.wrapping_add(user)
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_proto48::messages::{SvcParseContext, parse_svc_stream};

    #[test]
    fn cl_messages_counts_what_was_parsed() {
        let mut ctx = SvcParseContext::new();
        // Two `svc_nop` and a `svc_print`.
        parse_svc_stream(&[1, 1, 8, b'h', b'i', 0], &mut ctx).expect("a stream");
        assert_eq!(
            message_load_lines(&ctx.load),
            [
                "-------- Message Load ---------",
                "1:svc_nop: 2 msgs:0.00K",
                "8:svc_print: 1 msgs:0.00K",
                "User messages:  0:0.00K",
                "------ End:  3 Total----",
            ]
        );
    }
}
