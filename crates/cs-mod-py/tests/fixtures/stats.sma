// The half of `live_clock.rs` that is an AMXX plugin. Rebuild with:
// amxxpc stats.sma -ostats.amxx
#include <amxmodx>
#include <csx>
#include <nvault>

public plugin_init() {
	register_plugin("stats", "1.0", "tests")
	set_task(1.0, "look", .flags = "b")
}

public look() {
	new sums[5], stats[STATSX_MAX_STATS], body[MAX_BODYHITS]
	for (new id = 1; id <= 32; id++) {
		if (!is_user_connected(id) || !get_user_wstats(id, 0, stats, body))
			continue
		sums[0] += stats[STATSX_SHOTS]
		sums[1] += stats[STATSX_HITS]
		sums[2] += stats[STATSX_DAMAGE]
		sums[3] += stats[STATSX_KILLS]
		sums[4] += stats[STATSX_DEATHS]
	}
	new vip[8]
	nvault_get(nvault_open("bank"), "vip", vip, charsmax(vip))
	log_amx("vault %s", vip)
	log_amx("sums %d %d %d %d %d", sums[0], sums[1], sums[2], sums[3], sums[4])
}
