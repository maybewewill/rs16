// The rounds as AMXX plugins follow them, by the lines of the log. Rebuild with:
// amxxpc round_log.sma -oround_log.amxx
#include <amxmodx>

public plugin_init() {
	register_plugin("round_log", "1.0", "tests")
	register_logevent("round_start", 2, "1=Round_Start")
	register_logevent("round_end", 2, "1=Round_End")
	register_logevent("cts_win", 6, "3=CTs_Win", "3=All_Hostages_Rescued")
	register_logevent("t_wins", 6, "3=Terrorists_Win")
	register_logevent("joined", 3, "1=joined team")
	register_logevent("suicide", 3, "1&suicide")
}

public round_start() {
	server_print("amxx: start")
	new players[32], count
	get_players(players, count, "ae", "TERRORIST")
	for (new i = 0; i < count; i++)
		user_kill(players[i])
}

public round_end() server_print("amxx: end")
public t_wins() server_print("amxx: t")

public cts_win() {
	new score[16]
	read_logargv(4, score, charsmax(score))
	server_print("amxx: ct %s", score)
}

public joined() {
	new who[80], name[32], id, auth[32], team[16]
	read_logargv(0, who, charsmax(who))
	parse_loguser(who, name, charsmax(name), id, auth, charsmax(auth), team, charsmax(team))
	new slot = find_player("k", id)
	server_print("amxx: joined %s [%s] %d", auth, team, slot && is_user_bot(slot))
}

public suicide() server_print("amxx: suicide")
