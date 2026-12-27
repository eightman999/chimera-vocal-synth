/** A computer key (string) or pointer (number) owns the pitch it started,
 * even if the body or octave changes before it lifts. Like Web MIDI, the
 * page plays one note per pitch until its last owner lifts. */
export class KeyPresses {
  private down = new Map<string | number, number>();

  private held(midi: number): boolean {
    for (const pitch of this.down.values()) if (pitch === midi) return true;
    return false;
  }

  press(key: string | number, midi: number, on: (note: number) => void): void {
    if (this.down.has(key)) return;
    const first = !this.held(midi);
    this.down.set(key, midi);
    if (first) on(midi);
  }

  release(key: string | number, off: (note: number) => void): void {
    const midi = this.down.get(key);
    if (midi === undefined) return;
    this.down.delete(key);
    if (!this.held(midi)) off(midi);
  }

  releaseAll(off: (note: number) => void): void {
    const notes = new Set(this.down.values());
    this.down.clear();
    for (const midi of notes) off(midi);
  }
}
