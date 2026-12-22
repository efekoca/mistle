import { curve } from './shape.js';
import { frames, pose, phases } from './motion.js';
import { walkFrames, walkPhases, walkPose } from './walk.js';
import { playFrames, playPhases, playPose, createSnowball, setSnowball } from './play.js';

export const clips = {
  rest: { name: 'Uyku', frames, phases, pose },
  walk: { name: 'Yürüyüş', frames: walkFrames, phases: walkPhases, pose: walkPose },
  play: { name: 'Kartopu', frames: playFrames, phases: playPhases, pose: playPose },
};

export const snowOpacity = (ball) => 1 - curve(5.35, 6.34, ball.position.z);

export function bindClips(stage, ball = createSnowball()) {
  const [snow, shade] = ball.children;
  snow.material.transparent = true;
  stage.scene.add(ball);
  return (id, frame) => {
    const clip = clips[id];
    const f = ((frame % clip.frames) + clip.frames) % clip.frames;
    clip.pose(stage.cat, f);
    ball.visible = id === 'play';
    if (ball.visible) {
      setSnowball(ball, f);
      // Avoid a hard cut at the edge of the native 288 pt texture.
      const opacity = snowOpacity(ball);
      snow.material.opacity = opacity;
      shade.material.opacity *= opacity;
      if (!opacity) ball.visible = false;
    }
    return clip.phases.filter(([k]) => f >= k).at(-1)[1];
  };
}
