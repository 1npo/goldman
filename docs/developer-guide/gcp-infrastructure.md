# GCP infrastructure

Part of the [goldman developer guide](../DEVELOPER_GUIDE.md).

The [webhook relay](../architecture/modules/relay.md) and its queue live in the Google Cloud project `goldman-1npo` (display name `goldman`; the ID `goldman` was taken), region `us-east1`. Relay URL: `https://goldman-relay-532034962511.us-east1.run.app`.

| Resource | Settings |
|---|---|
| Cloud Run service `goldman-relay` | Function `handle_webhook` from `relay/`, base image `python313`, service account `goldman-relay`, public (`--allow-unauthenticated`), at most 2 instances. Env `PLAID_ENV`, `PUBSUB_TOPIC`; secrets `PLAID_CLIENT_ID`, `PLAID_SECRET`. |
| Topic `goldman-plaid` | Verified webhooks. |
| Subscription `goldman-plaid` | Pull, ack deadline 60 s, retention 7 days, dead letters to `goldman-plaid-dlq` after 5 deliveries. `goldman server` pulls it. |
| Topic and subscription `goldman-plaid-dlq` | Messages that failed 5 deliveries, kept 7 days for inspection. |
| Secrets `goldman-plaid-client-id`, `goldman-plaid-secret` | Plaid credentials for the relay's key fetch; replicated in `us-east1` only. The secret holds the sandbox or production secret, matching the relay's `PLAID_ENV`. |
| Service account `goldman-relay` | Publisher on topic `goldman-plaid`; secret accessor on the two secrets. Nothing else. |
| Service account `goldman-home` | Subscriber on subscription `goldman-plaid`. Nothing else. Its key is in `pass` at `gcp/home-key.json` (`GCP_HOME_KEY` for goldman). |
| Pub/Sub service agent `service-<number>@gcp-sa-pubsub.iam.gserviceaccount.com` | Publisher on `goldman-plaid-dlq`, subscriber on `goldman-plaid`, so it can move dead letters. |

All bindings are on the resource, not the project. Source deploys also create the Artifact Registry repository `cloud-run-source-deploy` in `us-east1`.

## Set it up

The order matters. Run as an owner of the project; `P`, `N` (project number), and `R` are set in the first block. Steps marked **(user)** enter secrets and are run only by the user.

```sh
P=goldman-1npo; R=us-east1
gcloud projects create $P --name=goldman
# (user) link a billing account: https://console.cloud.google.com/billing/linkedaccount?project=goldman-1npo
N=$(gcloud projects describe $P --format='value(projectNumber)')
gcloud services enable run.googleapis.com pubsub.googleapis.com secretmanager.googleapis.com \
  cloudbuild.googleapis.com artifactregistry.googleapis.com --project $P

gcloud pubsub topics create goldman-plaid goldman-plaid-dlq --project $P
gcloud pubsub subscriptions create goldman-plaid --topic=goldman-plaid --ack-deadline=60 \
  --dead-letter-topic=goldman-plaid-dlq --max-delivery-attempts=5 \
  --message-retention-duration=7d --project $P
gcloud pubsub subscriptions create goldman-plaid-dlq --topic=goldman-plaid-dlq \
  --message-retention-duration=7d --project $P

AGENT=serviceAccount:service-$N@gcp-sa-pubsub.iam.gserviceaccount.com
gcloud pubsub topics add-iam-policy-binding goldman-plaid-dlq --member=$AGENT \
  --role=roles/pubsub.publisher --project $P
gcloud pubsub subscriptions add-iam-policy-binding goldman-plaid --member=$AGENT \
  --role=roles/pubsub.subscriber --project $P

gcloud iam service-accounts create goldman-relay --display-name="goldman webhook relay" --project $P
gcloud iam service-accounts create goldman-home --display-name="goldman home server (listen)" --project $P
RELAY=serviceAccount:goldman-relay@$P.iam.gserviceaccount.com
HOME_SA=serviceAccount:goldman-home@$P.iam.gserviceaccount.com
gcloud pubsub topics add-iam-policy-binding goldman-plaid --member=$RELAY \
  --role=roles/pubsub.publisher --project $P
gcloud pubsub subscriptions add-iam-policy-binding goldman-plaid --member=$HOME_SA \
  --role=roles/pubsub.subscriber --project $P
for s in goldman-plaid-client-id goldman-plaid-secret; do
  gcloud secrets create $s --replication-policy=user-managed --locations=$R --project $P
  gcloud secrets add-iam-policy-binding $s --member=$RELAY \
    --role=roles/secretmanager.secretAccessor --project $P
done

# (user) secret values, straight from pass; nothing is printed
pass show plaid/client_id | head -n1 | tr -d '\n' |
  gcloud secrets versions add goldman-plaid-client-id --data-file=- --project $P
pass show plaid/secret_sandbox | head -n1 | tr -d '\n' |
  gcloud secrets versions add goldman-plaid-secret --data-file=- --project $P

gcloud run deploy goldman-relay --source relay --function handle_webhook --base-image python313 \
  --region $R --service-account goldman-relay@$P.iam.gserviceaccount.com \
  --allow-unauthenticated --max-instances=2 \
  --set-env-vars PLAID_ENV=sandbox,PUBSUB_TOPIC=projects/$P/topics/goldman-plaid \
  --set-secrets PLAID_CLIENT_ID=goldman-plaid-client-id:latest,PLAID_SECRET=goldman-plaid-secret:latest \
  --project $P --quiet
# Service URL: https://goldman-relay-532034962511.us-east1.run.app

# (user) the home key goes straight into pass; the file lives on tmpfs for a moment
K="$XDG_RUNTIME_DIR/goldman-home-key.json"
gcloud iam service-accounts keys create "$K" \
  --iam-account=goldman-home@$P.iam.gserviceaccount.com --project $P &&
  pass insert -m gcp/home-key.json < "$K"; rm -f "$K"
```

Then set `plaid.webhook_url` and run `goldman items set-webhook --all` (user guide [Set up webhooks](../user-guide/real-time-updates.md#set-up-webhooks)). Check the result:

```sh
gcloud pubsub subscriptions describe goldman-plaid --project $P \
  --format='yaml(ackDeadlineSeconds,deadLetterPolicy,messageRetentionDuration)'
gcloud run services describe goldman-relay --region $R --project $P \
  --format='value(spec.template.spec.serviceAccountName,spec.template.metadata.annotations."autoscaling.knative.dev/maxScale")'
# goldman-relay@goldman-1npo.iam.gserviceaccount.com	2
```

The buildpack installs the relay's dependencies from `relay/uv.lock` with uv (no `requirements.txt`; one would take precedence) and picks Python from `--base-image`. `relay/.gcloudignore` keeps `.venv/` and the tests out of the upload.

## Day-to-day operations

### Redeploy the relay

After changing `relay/`, run the `gcloud run deploy` command again. Env vars and secrets stay as they were unless the flags change them.

### Logs

```sh
gcloud logging read 'resource.type="cloud_run_revision" AND resource.labels.service_name="goldman-relay"' \
  --project goldman-1npo --limit 20 --format='value(timestamp,textPayload)'
```

- Rejections log their reason (`rejected webhook: body hash mismatch`).
- Webhooks it couldn't check, which Plaid retries, log `could not check webhook: ...`.

### Switch the relay to production

One relay serves one Plaid environment.

1. **(user)** Add the production secret as a new version:

   ```sh
   pass show plaid/secret | head -n1 | tr -d '\n' |
     gcloud secrets versions add goldman-plaid-secret --data-file=- --project goldman-1npo
   ```

2. Set the relay's environment:

   ```sh
   gcloud run services update goldman-relay --region us-east1 --project goldman-1npo \
     --update-env-vars PLAID_ENV=production
   ```

3. Set the webhook on the production Items:

   ```sh
   PLAID_ENV=production goldman items set-webhook --all
   ```

Sandbox Items' webhooks then fail verification (401) until a second, sandbox relay is deployed.

### Rotate the Plaid secret

1. Add a new version as above. The next new relay instance reads `latest`.
2. Force a new instance:

   ```sh
   gcloud run services update goldman-relay --region us-east1 --project goldman-1npo \
     --update-labels rotated=$(date +%s)
   ```

3. Disable the old version:

   ```sh
   gcloud secrets versions disable <n> --secret goldman-plaid-secret --project goldman-1npo
   ```

### Rotate the home key

1. **(user)** Create a new key into `pass`, as in the setup.
2. Restart `goldman-server`.
3. Find the old key and delete it:

   ```sh
   gcloud iam service-accounts keys list \
     --iam-account=goldman-home@goldman-1npo.iam.gserviceaccount.com --managed-by=user
   gcloud iam service-accounts keys delete <key-id> \
     --iam-account=goldman-home@goldman-1npo.iam.gserviceaccount.com
   ```

### Inspect dead letters

```sh
gcloud pubsub subscriptions pull goldman-plaid-dlq --limit 5 --project goldman-1npo
```

Add `--auto-ack` to discard them.
