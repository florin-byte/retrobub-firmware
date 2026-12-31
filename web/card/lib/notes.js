import { compare } from './rules.js';

const kinds = {
  'list-unmatched': count => `${count} list lines found no game`,
  'disc-data': count => `${count} disc files are part of a game named by a .cue — normal`,
  'cover-absent': count => `${count} games have no cover with their title in the cover library`,
  'download-failed': count => `${count} games could not download a cover because of network or limits`,
  'list-failed': count => `${count} cover lists could not be read`,
  'download-limit': count => `${count} download limits reached`,
  'list-incomplete': count => `${count} incomplete cover lists`,
  'cover-invalid': count => `${count} covers could not be used`,
  'cue-unreadable': count => `${count} disc files left aside because a .cue could not be read`,
  'folder-skipped': count => `${count} reserved folders containing game files skipped`,
  'core-invalid': count => `${count} invalid or missing core descriptions skipped`,
  'console-board': () => 'Console pictures were not made: no board was chosen',
  'console-picture': count => `${count} console pictures could not be made`,
  'console-invalid': count => `${count} console pictures cannot be changed because of invalid core ids`,
  'ambiguous': count => `${count} files have an ambiguous game extension`,
  'path-long': count => `${count} game paths exceed 255 bytes`,
  'previous-invalid': count => `${count} previous cover files could not be used`,
  storage: count => `${count} cover list storage problems`,
};

export function noteGroups(notes) {
  return Object.entries(kinds).flatMap(([kind, label]) => {
    const entries = notes.filter(note => note.kind === kind).sort((left, right) =>
      compare(left.path ?? '', right.path ?? '') || compare(left.message, right.message));
    return entries.length ? [{ kind, normal: kind === 'disc-data', label: label(entries.length), entries }] : [];
  });
}

export function reportTitle(notes) {
  const normal = notes.filter(note => note.kind === 'disc-data').length;
  return `Notices (${notes.length - normal}); files left aside normally (${normal})`;
}

export function notesText(notes) {
  const groups = noteGroups(notes);
  if (!groups.length) return 'None.\n';
  const summary = groups.map(group => group.label).join('\n');
  const details = groups.map(group => `${group.label}:\n`
    + group.entries.map(note => `  ${note.path ? note.path + ': ' : ''}${note.message}`).join('\n'));
  return `${summary}\n\n${details.join('\n\n')}\n`;
}

export function resultOutcome(downloads) {
  const noLists = downloads.systems > 0 && downloads.listsRead === 0;
  const warning = noLists || downloads.failed > downloads.needed / 4;
  if (!warning) {
    return { warning, title: 'Done. Your card is ready.',
      message: 'Safely eject it from your computer before unplugging it.' };
  }
  const cause = noLists ? 'No cover lists could be read.'
    : `${downloads.failed} of ${downloads.needed} needed covers failed because of network or download limits.`;
  return { warning, title: 'The game list is ready, but covers could not be downloaded.',
    message: `${cause} Run Prepare card again later; covers already saved are kept.` };
}
