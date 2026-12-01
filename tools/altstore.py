"""Writes packaging/altstore.json for a finished package: python tools/altstore.py <Rillune-x.ipa> <date>"""
import json, os, re, sys
ipa, date = sys.argv[1], sys.argv[2]
version = re.search(r'Rillune-([0-9.]+)\.ipa$', ipa).group(1)
at = 'https://raw.githubusercontent.com/Apisalam/rillune/main/'
here = f'https://github.com/Apisalam/rillune/releases/download/v{version}/Rillune-{version}.ipa'
icon = at + 'assets/hicolor/256x256/apps/rillune.png'
about = 'A light music player. YouTube Music, SoundCloud, your own files, your music server and the Internet Archive in one place, with lyrics, mixes made every day and a sound lab. Free, open source, no account, no advertising.'
source = {
    'name': 'Rillune', 'identifier': 'app.rillune.source', 'iconURL': icon, 'website': 'https://github.com/Apisalam/rillune', 'tintColor': '#5247d1',
    'apps': [{
        'name': 'Rillune', 'bundleIdentifier': 'app.rillune.player', 'developerName': 'Rillune', 'subtitle': 'All your music in one place',
        'localizedDescription': about, 'iconURL': icon, 'tintColor': '#5247d1', 'category': 'entertainment',
        'version': version, 'versionDate': date, 'downloadURL': here, 'size': os.path.getsize(ipa), 'minOSVersion': '15.0',
        'versions': [{'version': version, 'date': date, 'localizedDescription': f'See the notes of {version}.', 'downloadURL': here, 'size': os.path.getsize(ipa), 'minOSVersion': '15.0'}],
        'appPermissions': {'entitlements': [], 'privacy': {'NSLocalNetworkUsageDescription': 'Rillune looks for your televisions, speakers and music server.'}},
    }],
    'news': [],
}
json.dump(source, open(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'packaging', 'altstore.json'), 'w', encoding='utf8', newline='\n'), indent=2)
print('wrote', version, os.path.getsize(ipa))
