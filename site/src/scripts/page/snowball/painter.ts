import fragmentSource from './ball.frag.glsl';
import vertexSource from './ball.vert.glsl';

export interface BallPainter {
    resize(size: number): void;
    paint(angle: number, growth: number): void;
}

const linkProgram = (gl: WebGLRenderingContext): WebGLProgram => {
    const program = gl.createProgram();
    const sources = [
        [gl.VERTEX_SHADER, vertexSource],
        [gl.FRAGMENT_SHADER, fragmentSource],
    ] as const;
    for (const [type, source] of sources) {
        const shader = gl.createShader(type) as WebGLShader;
        gl.shaderSource(shader, source);
        gl.compileShader(shader);
        gl.attachShader(program, shader);
    }
    gl.bindAttribLocation(program, 0, 'corner');
    gl.linkProgram(program);
    return program;
};

// Asking about a program that is still being compiled would hold up the page.
const whenLinked = async (gl: WebGLRenderingContext, program: WebGLProgram): Promise<boolean> => {
    const parallel = gl.getExtension('KHR_parallel_shader_compile');
    while (parallel && !gl.getProgramParameter(program, parallel.COMPLETION_STATUS_KHR)) {
        await new Promise((resolve) => setTimeout(resolve, 30));
        if (gl.isContextLost()) return false;
    }
    return Boolean(gl.getProgramParameter(program, gl.LINK_STATUS));
};

export const createBallPainter = async (canvas: HTMLCanvasElement): Promise<BallPainter | null> => {
    const gl = canvas.getContext('webgl', { antialias: false });
    if (!gl || gl.isContextLost()) return null;
    const program = linkProgram(gl);
    if (!(await whenLinked(gl, program))) return null;

    gl.useProgram(program);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    const canvasSize = gl.getUniformLocation(program, 'canvasSize');
    const angleAt = gl.getUniformLocation(program, 'angle');
    const growthAt = gl.getUniformLocation(program, 'growth');

    return {
        resize(size) {
            canvas.width = canvas.height = size;
            gl.viewport(0, 0, size, size);
            gl.uniform2f(canvasSize, size, size);
        },
        paint(angle, growth) {
            gl.uniform1f(angleAt, angle);
            gl.uniform1f(growthAt, growth);
            gl.clear(gl.COLOR_BUFFER_BIT);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
        },
    };
};
