// The half of `live_messages.rs` that is an AMXX plugin. Rebuild with:
// amxxpc messages.sma -omessages.amxx
#include <amxmodx>

new icon

public plugin_init() {
	register_plugin("messages", "1.0", "tests")
	icon = get_user_msgid("StatusIcon")
	register_message(icon, "heard")
	set_task(1.5, "send")
}

public send() {
	emessage_begin(MSG_ONE, icon, _, 1)
	ewrite_byte(1)
	ewrite_string("from_amxx")
	ewrite_byte(1)
	ewrite_byte(2)
	ewrite_byte(3)
	emessage_end()
}

public heard(id, dest, player) {
	new name[32]
	get_msg_arg_string(2, name, charsmax(name))
	server_print("amxx heard %s", name)
	if (equal(name, "from_python"))
		set_msg_arg_string(2, "amxx")
}
