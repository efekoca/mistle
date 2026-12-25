export class Spring {
    value = 0;
    private speed = 0;

    jump(to: number): void {
        this.value = to;
        this.speed = 0;
    }

    move(to: number, stiffness: number, dt: number): boolean {
        const offset = this.value - to;
        const pull = this.speed + stiffness * offset;
        const decay = Math.exp(-stiffness * dt);
        this.value = to + (offset + pull * dt) * decay;
        this.speed = (this.speed - stiffness * pull * dt) * decay;
        return Math.abs(offset) > 0.15 || Math.abs(this.speed) > 4;
    }
}
