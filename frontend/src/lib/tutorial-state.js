// Where the tutorial stopped, kept in this browser: `off` once the user turned it off for good, else the step to
// reopen at and the demo service the tutorial created. Read by the first screen, which offers the tutorial or not;
// everything else about it is loaded when it opens (components/TutorialPanel.svelte).
const TUTORIAL_KEY = 'mimicway-tutorial';
const OFF = 'off';

function stored() {
  try {
    return localStorage.getItem(TUTORIAL_KEY);
  } catch {
    // Storage unavailable (private mode, sandboxed frame): offered each time, from its first step.
    return null;
  }
}

function store(value) {
  try {
    if (value === null) localStorage.removeItem(TUTORIAL_KEY);
    else localStorage.setItem(TUTORIAL_KEY, value);
  } catch {
    // Not remembered across reloads.
  }
}

export const isTutorialOff = () => stored() === OFF;
export const turnTutorialOff = () => store(OFF);

/** `{ step, service: { name, group_name } }`, or null: never opened, finished, or not something this module wrote. */
export function tutorialProgress() {
  try {
    const { step, service } = JSON.parse(stored());
    return typeof step === 'string' && typeof service?.name === 'string' ? { step, service } : null;
  } catch {
    return null;
  }
}

export const saveTutorialProgress = (progress) => store(progress && JSON.stringify(progress));
