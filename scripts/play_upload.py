#!/usr/bin/env python3
"""Upload a Nightjar release bundle or store listing metadata to Google Play.

Run by .github/workflows/play.yml when a GitHub release is published (or on
demand with --sync-listing to push store listing copy and images from
fastlane/metadata/android). It opens an edit, uploads the bundle with its R8
mapping and native symbols (or updates listings and graphics), and commits.

The service account key (JSON) comes from the PLAY_SERVICE_ACCOUNT_JSON
environment variable. By default, committing uses changesInReviewBehavior=ERROR_IF_IN_REVIEW
so an edit never silently cancels a Google Play review that is already in progress
(pass --cancel-in-review to override for an urgent hotfix, or --skip-if-in-review
to discard the edit and exit 0 with a warning). When Play accepts only a draft
release, the script retries as a draft and says so, and the release is rolled out
from Play Console.

New bundles go to the beta track. --promote moves a beta release to production once
Google has approved it, and --withdraw-production takes back a production release
that is not public yet.
"""

import argparse
import hashlib
import json
import os
import sys
from pathlib import Path

PACKAGE = 'com.butterpollo.client'
# Play's character limits per language.
NOTES_LIMIT = 500
TITLE_LIMIT = 30
SHORT_DESC_LIMIT = 80
FULL_DESC_LIMIT = 4000
# Fastlane folder name -> Play language code, where they differ.
LOCALES = {'de': 'de-DE'}
DRAFT_APP_ERROR = 'Only releases with status draft may be created on draft app'
IN_REVIEW_REASON = 'CHANGES_ALREADY_IN_REVIEW'
IN_REVIEW_MESSAGE = 'already have changes in review'
BEHAVIOR_ERROR_IF_IN_REVIEW = 'ERROR_IF_IN_REVIEW'
BEHAVIOR_CANCEL_IN_REVIEW = 'CANCEL_IN_REVIEW_AND_SUBMIT'
STATE_PREFIX = 'RELEASE_LIFECYCLE_STATE_'
STATE_PUBLISHED = STATE_PREFIX + 'PUBLISHED'

SINGLE_IMAGES = (
    ('icon', 'icon.png'),
    ('featureGraphic', 'featureGraphic.png'),
    ('tvBanner', 'tvBanner.png'),
)
SCREENSHOT_DIRS = (
    'phoneScreenshots',
    'sevenInchScreenshots',
    'tenInchScreenshots',
    'tvScreenshots',
)
IMAGE_SUFFIXES = {'.png', '.jpg', '.jpeg'}
MAX_SCREENSHOTS = 8


def play_locale(folder_name):
    return LOCALES.get(folder_name, folder_name)


def release_notes(metadata_dir, version_code):
    """Release notes for every locale that has a changelog for this versionCode."""
    notes = []
    for locale_dir in sorted(Path(metadata_dir).iterdir()):
        if not locale_dir.is_dir():
            continue
        changelog = locale_dir / 'changelogs' / f'{version_code}.txt'
        if not changelog.is_file():
            continue
        text = changelog.read_text(encoding='utf-8').strip()
        if len(text) > NOTES_LIMIT:
            raise ValueError(f'{changelog} has {len(text)} characters; Google Play allows {NOTES_LIMIT}')
        if text:
            notes.append({'language': play_locale(locale_dir.name), 'text': text})
    return notes


def store_listings(metadata_dir):
    """Store listing text fields for every locale that has title/description files."""
    listings = []
    field_specs = (
        ('title.txt', 'title', TITLE_LIMIT),
        ('short_description.txt', 'shortDescription', SHORT_DESC_LIMIT),
        ('full_description.txt', 'fullDescription', FULL_DESC_LIMIT),
    )
    for locale_dir in sorted(Path(metadata_dir).iterdir()):
        if not locale_dir.is_dir():
            continue
        body = {}
        for filename, key, limit in field_specs:
            path = locale_dir / filename
            if not path.is_file():
                continue
            text = path.read_text(encoding='utf-8').strip()
            if len(text) > limit:
                raise ValueError(f'{path} has {len(text)} characters; Google Play allows {limit}')
            if text:
                body[key] = text
        if body:
            lang = play_locale(locale_dir.name)
            body['language'] = lang
            listings.append(body)
    return listings


def store_images(metadata_dir):
    """Store listing graphics and screenshots grouped as (language, imageType, [paths])."""
    uploads = []
    for locale_dir in sorted(Path(metadata_dir).iterdir()):
        images_dir = locale_dir / 'images'
        if not images_dir.is_dir():
            continue
        lang = play_locale(locale_dir.name)
        for image_type, filename in SINGLE_IMAGES:
            path = images_dir / filename
            if path.is_file():
                uploads.append((lang, image_type, [path]))
        for image_type in SCREENSHOT_DIRS:
            slot_dir = images_dir / image_type
            # Play's 7-inch and 10-inch tablet slots share the same 16:9 captures unless overridden.
            if not slot_dir.is_dir() and image_type == 'tenInchScreenshots':
                slot_dir = images_dir / 'sevenInchScreenshots'
            if not slot_dir.is_dir():
                continue
            files = sorted(
                p for p in slot_dir.iterdir()
                if p.is_file() and p.suffix.lower() in IMAGE_SUFFIXES
            )
            if len(files) > MAX_SCREENSHOTS:
                raise ValueError(f'{slot_dir} has {len(files)} images; Google Play allows {MAX_SCREENSHOTS}')
            if files:
                uploads.append((lang, image_type, files))
    return uploads


def track_release(version_code, name, status, notes):
    release = {'name': name, 'versionCodes': [str(version_code)], 'status': status}
    if notes:
        release['releaseNotes'] = notes
    return release


def file_sha256(path):
    digest = hashlib.sha256()
    with Path(path).open('rb') as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b''):
            digest.update(chunk)
    return digest.hexdigest().lower()


def find_existing_bundle_version_code(edits, edit_id, bundle_sha256):
    """Return the versionCode of an already-uploaded bundle matching bundle_sha256, if any."""
    target = bundle_sha256.lower()
    response = edits.bundles().list(packageName=PACKAGE, editId=edit_id).execute()
    for bundle in response.get('bundles', []):
        if bundle.get('sha256', '').lower() == target and 'versionCode' in bundle:
            return int(bundle['versionCode'])
    return None


def is_in_review_error(error):
    """Return True when Play rejected edits.commit because changes are already in review."""
    resp_status = getattr(getattr(error, 'resp', None), 'status', None)
    if resp_status is None:
        resp_status = getattr(error, 'status_code', None)
    if resp_status is not None and int(resp_status) != 400:
        return False
    content = getattr(error, 'content', None)
    if isinstance(content, bytes):
        content = content.decode('utf-8', errors='replace')
    if isinstance(content, str) and content.strip():
        try:
            payload = json.loads(content)
        except ValueError:
            payload = None
        if isinstance(payload, dict):
            err = payload.get('error', {})
            if isinstance(err, dict):
                for detail in err.get('details', []):
                    if isinstance(detail, dict) and detail.get('reason') == IN_REVIEW_REASON:
                        return True
                if IN_REVIEW_MESSAGE in str(err.get('message', '')).lower():
                    return True
    text = str(error)
    return IN_REVIEW_REASON in text or IN_REVIEW_MESSAGE in text.lower()


def commit_edit(
    edits,
    edit_id,
    *,
    cancel_in_review=False,
    skip_if_in_review=False,
    label='this edit',
    error_types=(Exception,),
):
    """Commit an edit without cancelling an active review unless cancel_in_review is True.

    Returns True if committed, False if skipped due to an active review when
    skip_if_in_review is True, or raises SystemExit when an active review blocks
    a non-skipping run.
    """
    behavior = BEHAVIOR_CANCEL_IN_REVIEW if cancel_in_review else BEHAVIOR_ERROR_IF_IN_REVIEW
    try:
        edits.commit(
            packageName=PACKAGE,
            editId=edit_id,
            changesInReviewBehavior=behavior,
        ).execute()
        return True
    except error_types as error:
        if cancel_in_review or not is_in_review_error(error):
            raise
        try:
            edits.delete(packageName=PACKAGE, editId=edit_id).execute()
        except Exception:
            pass
        if skip_if_in_review:
            print(
                f'::warning::Google Play already has changes in review; skipped {label} so '
                'the active review is not cancelled. Run the Google Play workflow by hand '
                'once approved (or with cancel_in_review=true for an urgent hotfix).'
            )
            return False
        raise SystemExit(
            f'Google Play already has changes in review; active review was left untouched '
            f'and {label} was not submitted. Wait for the current review to finish, or '
            're-run with --cancel-in-review to cancel it and submit this change instead.'
        ) from error


def release_states(publisher, track):
    """(name, versionCodes, review state) of every current release on a track."""
    response = publisher.applications().tracks().releases().list(
        parent=f'applications/{PACKAGE}/tracks/{track}').execute()
    return [
        (
            release.get('releaseName', ''),
            sorted(int(artifact['versionCode']) for artifact in release.get('activeArtifacts', [])),
            release.get('releaseLifecycleState', STATE_PREFIX + 'UNSPECIFIED'),
        )
        for release in response.get('releases', [])
    ]


def newest_published_code(states):
    """The highest versionCode users can get from a track, or None."""
    return max((code for _, codes, state in states if state == STATE_PUBLISHED for code in codes), default=None)


def promotable_code(beta_states, production_states, version):
    """The versionCode of a beta release that may go to production; exits with the reason if none may."""
    found = [(codes, state) for name, codes, state in beta_states if name == version]
    if len(found) != 1 or len(found[0][0]) != 1:
        raise SystemExit(f'{version} is not on the beta track as one release with one bundle; nothing was changed')
    (code,), state = found[0]
    if state != STATE_PUBLISHED:
        raise SystemExit(f'{version} ({code}) is not approved for beta yet '
                         f'(state: {state.removeprefix(STATE_PREFIX)}); nothing was changed')
    live = newest_published_code(production_states)
    if live is not None and live >= code:
        raise SystemExit(f'production already serves versionCode {live}; {version} ({code}) is not newer')
    return code


def promote(publisher, version, *, cancel_in_review=False, error_types=(Exception,)):
    """Give production the exact bundle beta testers have, replacing whatever waits there."""
    code = promotable_code(release_states(publisher, 'beta'), release_states(publisher, 'production'), version)
    edits = publisher.edits()
    edit_id = edits.insert(packageName=PACKAGE, body={}).execute()['id']
    beta = edits.tracks().get(packageName=PACKAGE, editId=edit_id, track='beta').execute()
    release = next((r for r in beta.get('releases', []) if r.get('versionCodes') == [str(code)]), None)
    if release is None or release.get('status') != 'completed':
        edits.delete(packageName=PACKAGE, editId=edit_id).execute()
        raise SystemExit(f'{version} ({code}) is halted or not fully rolled out on beta; nothing was changed')
    edits.tracks().update(
        packageName=PACKAGE, editId=edit_id, track='production',
        body={'track': 'production',
              'releases': [track_release(code, version, 'completed', release.get('releaseNotes', []))]},
    ).execute()
    commit_edit(edits, edit_id, cancel_in_review=cancel_in_review,
                label=f'{version} ({code}) on the production track', error_types=error_types)
    print(f'{version} ({code}) was sent from beta to production')


def withdraw_production(publisher, metadata_dir, *, error_types=(Exception,)):
    """Put production back to its public release, so that a newer one in review never goes out.

    Google cancels the open review and reviews the remaining changes again, a beta included.
    """
    states = release_states(publisher, 'production')
    # PUBLISHED includes halted and partly rolled-out releases, so with several of them
    # the newest may be the broken one.
    public = [(name, codes) for name, codes, state in states if state == STATE_PUBLISHED]
    if len(public) != 1 or len(public[0][1]) != 1:
        raise SystemExit(f'production has {len(public)} public releases, so the one to go back to is not clear; '
                         'nothing was changed, use Play Console')
    name, (live,) = public[0]
    edits = publisher.edits()
    edit_id = edits.insert(packageName=PACKAGE, body={}).execute()['id']
    track = edits.tracks().get(packageName=PACKAGE, editId=edit_id, track='production').execute()
    shown = {int(c): r.get('status') for r in track.get('releases', []) for c in r.get('versionCodes', [])}
    if shown.get(live, 'completed') != 'completed':
        edits.delete(packageName=PACKAGE, editId=edit_id).execute()
        raise SystemExit(f'the public release {name} ({live}) is {shown[live]}, and going back to it would '
                         'send it to everyone; nothing was changed, use Play Console')
    codes = set(shown).union(*(release_codes for _, release_codes, _ in states))
    waiting = sorted(code for code in codes if code > live)
    if not waiting:
        edits.delete(packageName=PACKAGE, editId=edit_id).execute()
        print(f'production has nothing newer than the public versionCode {live}; nothing was changed')
        return
    edits.tracks().update(
        packageName=PACKAGE, editId=edit_id, track='production',
        body={'track': 'production', 'releases': [track_release(live, name, 'completed',
                                                                 release_notes(metadata_dir, live))]},
    ).execute()
    commit_edit(edits, edit_id, cancel_in_review=True, label='the withdrawal', error_types=error_types)
    print(f'took back {", ".join(map(str, waiting))}; production stays on {name} ({live})')


def refuse_resubmitting_production(publisher):
    """Cancelling a review submits its changes again, so a waiting production release would go along."""
    for name, codes, state in release_states(publisher, 'production'):
        if state == STATE_PREFIX + 'IN_REVIEW':
            raise SystemExit(f'{name} ({", ".join(map(str, codes))}) is in review for production, and cancelling the '
                             'review would submit it again. Take it back with --withdraw-production first, or wait.')


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('--check', action='store_true',
                        help='only check access: open an edit, list the tracks and discard it')
    parser.add_argument('--sync-listing', action='store_true',
                        help='sync store listing text and images from --metadata without uploading a bundle')
    parser.add_argument('--promote', metavar='VERSION',
                        help='send a beta release that Google approved to production, such as 8.0.2')
    parser.add_argument('--withdraw-production', action='store_true',
                        help='take back a production release that is not public yet; restarts the open review')
    parser.add_argument('--bundle', type=Path)
    parser.add_argument('--mapping', type=Path)
    parser.add_argument('--native-symbols', type=Path)
    parser.add_argument('--metadata', type=Path, help='fastlane/metadata/android')
    parser.add_argument('--track', default='beta', choices=['internal', 'alpha', 'beta'],
                        help='internal, alpha (closed testing) or beta (open testing); production only takes --promote')
    parser.add_argument('--status', default='completed', choices=['completed', 'draft'])
    parser.add_argument('--name', help='release name shown in Play Console, such as 4.12.9')
    parser.add_argument('--cancel-in-review', action='store_true',
                        help='cancel any active Play review and submit this edit instead')
    parser.add_argument('--skip-if-in-review', action='store_true',
                        help='if Play already has changes in review, discard this edit and exit 0 with a warning')
    args = parser.parse_args(argv)
    if args.cancel_in_review and args.skip_if_in_review:
        parser.error('--cancel-in-review and --skip-if-in-review cannot be used together')
    if sum(map(bool, (args.check, args.sync_listing, args.promote, args.withdraw_production))) > 1:
        parser.error('--check, --sync-listing, --promote and --withdraw-production cannot be used together')
    if args.withdraw_production and not args.metadata:
        parser.error('--metadata is required with --withdraw-production')
    if args.promote or args.withdraw_production:
        return args
    if args.sync_listing:
        if not args.metadata:
            parser.error('--metadata is required with --sync-listing')
    elif not args.check and not (args.bundle and args.metadata and args.name):
        parser.error('--bundle, --metadata and --name are required unless --check or --sync-listing is given')
    return args


def main(argv=None):
    args = parse_args(argv)
    if args.sync_listing:
        listings = store_listings(args.metadata)
        images = store_images(args.metadata)
        if not listings and not images:
            sys.exit(f'no store listing text or images found under {args.metadata}')

    key = os.environ.get('PLAY_SERVICE_ACCOUNT_JSON', '')
    if not key.strip():
        sys.exit('PLAY_SERVICE_ACCOUNT_JSON is not set')

    # Imported here so the helpers above are testable without the Google client libraries.
    from google.oauth2 import service_account
    from googleapiclient.discovery import build
    from googleapiclient.errors import HttpError
    from googleapiclient.http import MediaFileUpload

    credentials = service_account.Credentials.from_service_account_info(
        json.loads(key), scopes=['https://www.googleapis.com/auth/androidpublisher'])
    publisher = build('androidpublisher', 'v3', credentials=credentials, cache_discovery=False)
    if args.promote:
        promote(publisher, args.promote, cancel_in_review=args.cancel_in_review, error_types=(HttpError,))
        return
    if args.withdraw_production:
        withdraw_production(publisher, args.metadata, error_types=(HttpError,))
        return
    if args.cancel_in_review and not args.check:
        refuse_resubmitting_production(publisher)
    edits = publisher.edits()

    edit_id = edits.insert(packageName=PACKAGE, body={}).execute()['id']
    if args.check:
        tracks = edits.tracks().list(packageName=PACKAGE, editId=edit_id).execute().get('tracks', [])
        edits.delete(packageName=PACKAGE, editId=edit_id).execute()
        for track in tracks:
            codes = sorted({code for release in track.get('releases', []) for code in release.get('versionCodes', [])})
            print(f"{track['track']}: {', '.join(codes) or 'no releases'}")
        for track in ('beta', 'production'):
            for name, codes, state in release_states(publisher, track):
                print(f"{track} {name} ({', '.join(map(str, codes))}): {state.removeprefix(STATE_PREFIX)}")
        print(f'access to {PACKAGE} works; nothing was changed')
        return

    if args.sync_listing:
        for listing in listings:
            lang = listing['language']
            edits.listings().update(
                packageName=PACKAGE, editId=edit_id, language=lang, body=listing,
            ).execute()
            print(f"updated listing {lang} (fullDescription: {len(listing.get('fullDescription', ''))} chars)")
        for lang, image_type, paths in images:
            edits.images().deleteall(
                packageName=PACKAGE, editId=edit_id, language=lang, imageType=image_type,
            ).execute()
            for path in paths:
                mimetype = 'image/jpeg' if path.suffix.lower() in ('.jpg', '.jpeg') else 'image/png'
                edits.images().upload(
                    packageName=PACKAGE, editId=edit_id, language=lang, imageType=image_type,
                    media_body=MediaFileUpload(str(path), mimetype=mimetype, resumable=False),
                ).execute()
            print(f'uploaded {len(paths)} {image_type} image(s) for {lang}: {", ".join(p.name for p in paths)}')
        if commit_edit(
            edits,
            edit_id,
            cancel_in_review=args.cancel_in_review,
            skip_if_in_review=args.skip_if_in_review,
            label=f'store listing sync for {PACKAGE}',
            error_types=(HttpError,),
        ):
            print(f'committed store listing sync for {PACKAGE}')
        return

    version_code = find_existing_bundle_version_code(edits, edit_id, file_sha256(args.bundle))
    reused_bundle = version_code is not None
    if reused_bundle:
        print(f'reusing already-uploaded {args.bundle.name} as versionCode {version_code} (matching SHA-256)')
    else:
        bundle = edits.bundles().upload(
            packageName=PACKAGE, editId=edit_id,
            media_body=MediaFileUpload(str(args.bundle), mimetype='application/octet-stream', resumable=True),
        ).execute()
        version_code = int(bundle['versionCode'])
        print(f'uploaded {args.bundle.name} as versionCode {version_code}')

    for path, kind in ((args.mapping, 'proguard'), (args.native_symbols, 'nativeCode')):
        if path:
            try:
                edits.deobfuscationfiles().upload(
                    packageName=PACKAGE, editId=edit_id, apkVersionCode=version_code, deobfuscationFileType=kind,
                    media_body=MediaFileUpload(str(path), mimetype='application/octet-stream', resumable=True),
                ).execute()
                print(f'uploaded {path.name} ({kind})')
            except HttpError as error:
                if reused_bundle:
                    print(f'::warning::could not re-upload {path.name} ({kind}) for reused versionCode {version_code}: {error}')
                else:
                    raise

    notes = release_notes(args.metadata, version_code)
    if not notes:
        print(f'::warning::no changelogs/{version_code}.txt in {args.metadata}; the release has no notes')

    status = args.status
    while True:
        try:
            edits.tracks().update(
                packageName=PACKAGE, editId=edit_id, track=args.track,
                body={'track': args.track, 'releases': [track_release(version_code, args.name, status, notes)]},
            ).execute()
            break
        except HttpError as error:
            if status != 'draft' and DRAFT_APP_ERROR in str(error):
                print('::warning::Google Play takes only draft releases until the app is first published; '
                      'uploading as a draft, roll it out in Play Console')
                status = 'draft'
                continue
            raise

    if commit_edit(
        edits,
        edit_id,
        cancel_in_review=args.cancel_in_review,
        skip_if_in_review=args.skip_if_in_review,
        label=f'{args.name} ({version_code}) on the {args.track} track',
        error_types=(HttpError,),
    ):
        print(f'{args.name} ({version_code}) is on the {args.track} track as {status}')


if __name__ == '__main__':
    main()
