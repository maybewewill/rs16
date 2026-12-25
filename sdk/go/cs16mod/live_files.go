//go:build wasm

package cs16mod

import "unsafe"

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
