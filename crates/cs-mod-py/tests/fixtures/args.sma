// The half of `an_amxx_plugin_reads_the_quotes_of_a_command` that is a plugin. Rebuild with:
// amxxpc args.sma -oargs.amxx
#include <amxmodx>

public plugin_init() {
	register_plugin("args", "1.0", "tests")
	register_clcmd("words", "words")
	register_clcmd("say", "words")
	register_srvcmd("words", "words")
}

// Gives what was typed, with ' for ", and the same as the plugins read it.
public words(id) {
	new typed[64], text[64]
	read_args(typed, charsmax(typed))
	copy(text, charsmax(text), typed)
	remove_quotes(text)
	replace_all(typed, charsmax(typed), "^"", "'")
	replace_all(text, charsmax(text), "^"", "'")
	new line[128]
	formatex(line, charsmax(line), "%s=%s", typed, text)
	set_cvar_string("hostname", line)
	return PLUGIN_HANDLED
}
