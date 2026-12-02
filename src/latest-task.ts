/** Finish the active operation, discard superseded results, then run only the newest request. */
export class LatestTask<Input, Output> {
  private sequence = 0;
  private pending: { input: Input; sequence: number } | undefined;
  private active = false;

  constructor(
    private readonly work: (input: Input) => Promise<Output>,
    private readonly accept: (output: Output, input: Input) => void,
    private readonly reject: (error: unknown, input: Input) => void,
    private readonly discard: (output: Output) => void = () => {},
  ) {}

  request(input: Input): void {
    this.pending = { input, sequence: ++this.sequence };
    void this.drain();
  }

  invalidate(): void {
    this.sequence++;
    this.pending = undefined;
  }

  private async drain(): Promise<void> {
    if (this.active) return;
    this.active = true;
    try {
      while (this.pending) {
        const task = this.pending;
        this.pending = undefined;
        try {
          const result = await this.work(task.input);
          if (task.sequence === this.sequence) this.accept(result, task.input);
          else this.discard(result);
        } catch (error) {
          if (task.sequence === this.sequence) this.reject(error, task.input);
        }
      }
    } finally {
      this.active = false;
    }
  }
}
