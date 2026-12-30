// Prints, as hex, the console picture (RBI1) the page makes of a PNG: node console-picture.mjs <png> <width> <height>
import { readFileSync } from 'node:fs';
import { consolePicture } from '../lib/images.js';
import { pillowDecoder } from './decode.js';
const [file, width, height] = process.argv.slice(2);
const decoder = pillowDecoder();
const image = await decoder.decode(readFileSync(file));
decoder.close();
process.stdout.write(Buffer.from(consolePicture(image, Number(width), Number(height))).toString('hex'));
