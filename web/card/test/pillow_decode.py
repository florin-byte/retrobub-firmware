"""Test-only image decoding; processing and binary output are JavaScript's job."""
import base64
import io
import json
import sys
from PIL import Image

for line in sys.stdin:
    request = json.loads(line)
    try:
        with Image.open(io.BytesIO(base64.b64decode(request['bytes']))) as source:
            image = source.convert('RGBA')
            result = {'id': request['id'], 'width': image.width, 'height': image.height,
                      'data': base64.b64encode(image.tobytes()).decode('ascii')}
    except (OSError, ValueError) as error:
        result = {'id': request['id'], 'error': str(error)}
    print(json.dumps(result), flush=True)
