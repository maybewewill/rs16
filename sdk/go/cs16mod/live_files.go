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

// What goes over at once.
const filePiece = 3 * 1024

// ReadFile gives the text of a file in the plugin's own folder. It is false if there is no such
// file.
func ReadFile(path string) (string, bool, error) {
	var all strings.Builder
	for {
		piece, err := Live("file_read", path, int64(all.Len()), int32(filePiece))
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

func putFile(path, text string, more bool) error {
	for {
		end := min(len(text), filePiece)
		for end < len(text) && !utf8.RuneStart(text[end]) {
			end--
		}
		if _, err := Live("file_write", path, text[:end], more); err != nil {
			return err
		}
		if text, more = text[end:], true; text == "" {
			return nil
		}
	}
}

// DeleteFile deletes a file or an empty folder. It is false if it was not there.
func DeleteFile(path string) (bool, error) { return liveBool("file_delete", path) }

// RenameFile gives a file another name, in the place of a file that has it. It is false if there
// was no such file.
func RenameFile(path, to string) (bool, error) { return liveBool("file_rename", path, to) }

// ListFiles gives the names in a folder in their order, those of folders with a / behind. An empty
// folder is the one of the plugin. It is false if there is no such folder.
func ListFiles(folder string) ([]string, bool, error) {
	value, err := Live("file_list", folder)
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
	all, err := liveAs[[]any]("file_info", path)
	if err != nil || len(all) != 2 {
		return 0, 0, false, err
	}
	bytes, _ = all[0].(int64)
	written, _ = all[1].(int64)
	return bytes, written, true, nil
}

// LogEvent writes a line into the log of the server, with its date and time.
func LogEvent(line string) error {
	_, err := Live("log_event", line)
	return err
}
