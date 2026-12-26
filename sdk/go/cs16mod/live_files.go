//go:build wasm

package cs16mod

import (
	"strings"
	"unicode/utf8"
	"unsafe"
)

// Files of a plugin and what the clients download.

//go:wasmimport cs16_mod precache_model
func rawPrecacheModel(ptr unsafe.Pointer, length int32) int32

//go:wasmimport cs16_mod precache_generic
func rawPrecacheGeneric(ptr unsafe.Pointer, length int32) int32

// PrecacheModel names a model (models/x.mdl) or sprite for the clients to download. Call it in
// OnInit; it needs the permission entities.
func PrecacheModel(file string) int32 {
	p, n := strArg(file)
	return rawPrecacheModel(p, n)
}

// PrecacheGeneric names any other file for the clients to download.
func PrecacheGeneric(file string) int32 {
	p, n := strArg(file)
	return rawPrecacheGeneric(p, n)
}

// What goes over at once. The file changes with the last piece.
const filePiece = 3 * 1024

// ReadFile gives the text of a file in the plugin's own folder. It is false if there is no such
// file.
func ReadFile(path string) (string, bool, error) { return readWith("file_read", path) }

func readWith(call, path string) (string, bool, error) {
	var all strings.Builder
	for {
		piece, err := Live(call, path, int64(all.Len()), int32(filePiece))
		text, there := piece.(string)
		if err != nil || !there {
			return "", false, err
		}
		if text == "" {
			return all.String(), true, nil
		}
		all.WriteString(text)
	}
}

// WriteFile puts text in the place of what is in the file. It makes the folders of the path.
func WriteFile(path, text string) error { return putFile(path, text, false) }

// AppendFile puts text behind what is in the file.
func AppendFile(path, text string) error { return putFile(path, text, true) }

func putFile(path, text string, behind bool) error {
	for from := 0; ; {
		end := min(len(text), from+filePiece)
		for end < len(text) && !utf8.RuneStart(text[end]) {
			end--
		}
		more := end < len(text)
		_, err := Live("file_write", path, text[from:end], behind, int64(from), more)
		if err != nil || !more {
			return err
		}
		from = end
	}
}

// ReadBytes gives the bytes of a file in the plugin's own folder. It is false if there is no such
// file.
func ReadBytes(path string) ([]byte, bool, error) { return bytesWith("file_bytes", path) }

// ReadGameBytes is ReadBytes for a file of the game (permission game_files).
func ReadGameBytes(path string) ([]byte, bool, error) { return bytesWith("game_file_bytes", path) }

func bytesWith(call, path string) ([]byte, bool, error) {
	var all []byte
	for {
		value, err := Live(call, path, int64(len(all)), int32(filePiece))
		piece, there := value.([]byte)
		if err != nil || !there {
			return nil, false, err
		}
		if len(piece) == 0 {
			return all, true, nil
		}
		all = append(all, piece...)
	}
}

// WriteBytes puts bytes in the place of what is in the file, or behind it.
func WriteBytes(path string, bytes []byte, behind bool) error {
	for from := 0; ; {
		end := min(len(bytes), from+filePiece)
		more := end < len(bytes)
		_, err := Live("file_put_bytes", path, bytes[from:end], behind, int64(from), more)
		if err != nil || !more {
			return err
		}
		from = end
	}
}

// DeleteFile deletes a file or an empty folder. It is false if it was not there.
func DeleteFile(path string) (bool, error) { return liveBool("file_delete", path) }

// RenameFile gives a file another name, in the place of a file that has it. It is false if there
// was no such file.
func RenameFile(path, to string) (bool, error) { return liveBool("file_rename", path, to) }

// ListFiles gives the names in a folder in their order, those of folders with a / behind. An empty
// folder is the one of the plugin. It is false if there is no such folder.
func ListFiles(folder string) ([]string, bool, error) { return listWith("file_list", folder) }

func listWith(call, folder string) ([]string, bool, error) {
	value, err := Live(call, folder)
	all, there := value.([]any)
	if err != nil || !there {
		return nil, false, err
	}
	names := make([]string, 0, len(all))
	for _, name := range all {
		if name, ok := name.(string); ok {
			names = append(names, name)
		}
	}
	return names, true, nil
}

// FileInfo gives the bytes of a file and when it was written, in seconds since 1970. It is false if
// there is no such file.
func FileInfo(path string) (bytes, written int64, there bool, err error) {
	return infoWith("file_info", path)
}

func infoWith(call, path string) (bytes, written int64, there bool, err error) {
	all, err := liveAs[[]any](call, path)
	if err != nil || len(all) != 2 {
		return 0, 0, false, err
	}
	bytes, _ = all[0].(int64)
	written, _ = all[1].(int64)
	return bytes, written, true, nil
}

// ReadGameFile gives the text of a file of the game, like maps/de_dust2.txt (permission
// game_files). Maps, lists, sprites, .ini and .txt can be read; configuration, logs and what may
// hold passwords cannot. It is false if there is no such file.
func ReadGameFile(path string) (string, bool, error) { return readWith("game_file_read", path) }

// ListGameFiles gives the names in a folder of the game that can be read, those of folders with a /
// behind. It is false if there is no such folder.
func ListGameFiles(folder string) ([]string, bool, error) {
	return listWith("game_file_list", folder)
}

// GameFileInfo gives the bytes of a file of the game and when it was written. It is false if there
// is no such file.
func GameFileInfo(path string) (bytes, written int64, there bool, err error) {
	return infoWith("game_file_info", path)
}

// LogEvent writes a line into the log of the server, with its date and time.
func LogEvent(line string) error {
	_, err := Live("log_event", line)
	return err
}

// Hash is the hash of a text of at most 4000 bytes in hexadecimal digits. The kinds are crc32, md5,
// sha1, sha256, sha3_224 to sha3_512 and keccak_224 to keccak_512.
func Hash(text, kind string) (string, error) { return liveAs[string]("hash_text", text, kind) }

// HashFile is the hash of a file in the folder of the plugin, "" if there is no such file.
func HashFile(path, kind string) (string, error) { return liveAs[string]("hash_file", path, kind) }

// HashGameFile is the hash of a file of the game (permission game_files) of at most 64 MB.
func HashGameFile(path, kind string) (string, error) {
	return liveAs[string]("hash_game_file", path, kind)
}
